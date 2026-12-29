#!/usr/bin/env python3
"""Multi-service (sidecar) support for terminal-bench-4.1, derived from upstream.

Upstream tasks declare their extra services in tasks/<task>/environment/
docker-compose.yaml. Everything the platform needs about them is derived from that
file (and task.toml's [[verifier.collect]] / artifacts), never hand-copied:

  gen.py build  <task-checkout> <task> <verifier-image-repo> <tag> <env-image> <meta-dir>
        build.sh: build one image per service (evals/<bench>-<task>--<service>), and
        write the runner-side files into the overlay's /.meta.
  gen.py render <tasks-root>
        regenerate the committed derivatives from a checkout holding every task in
        sidecars/tasks.txt: the chart's pod-sidecars/terminal-bench-4.1.json and the
        generated blocks of compose.yaml. See sidecars/regen.sh.

Standard library only; `docker compose config` normalises the upstream compose file.
Design: see the README ("Multi-service tasks").
"""

import json
import math
import os
import re
import shlex
import subprocess
import sys
import tempfile

import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
BENCH = "terminal-bench-4.1"
MAIN = "main"
# What the pod already listens on: the gateway, the edge, otelcol. A sidecar on one of
# these cannot be hosted in the shared network namespace (the edge alone is movable).
RESERVED_PORTS = {4000: "gateway", 4317: "otelcol", 4318: "otelcol", 13133: "otelcol"}
EDGE_PORT = 4100
EDGE_MOVED_TO = ":4199"
# The agent's uid in the runner (Dockerfile): a task entrypoint that must be traceable
# by the agent runs as it. kv-live-surgery: the agent hot-swaps the server with ptrace,
# which needs the same uid (upstream runs both as root; our agent is not root).
MAIN_ENTRYPOINT_USER = {"kv-live-surgery": "1002"}


def die(msg):
    sys.exit(f"[sidecars] {msg}")


# ---------------------------------------------------------------- compose model


def compose_config(task_dir):
    env_dir = os.path.join(task_dir, "environment")
    src = os.path.join(env_dir, "docker-compose.yaml")
    with tempfile.TemporaryDirectory() as t:
        ov = os.path.join(t, "ov.yaml")
        # Harbor merges its own base config over `main`; give it an image so that
        # `config` accepts a main that upstream leaves to that base.
        open(ov, "w").write("services:\n  main:\n    image: tbench-main\n")
        out = subprocess.run(
            [
                "docker",
                "compose",
                "-f",
                src,
                "-f",
                ov,
                "--project-directory",
                env_dir,
                "-p",
                "tb",
                "config",
                "--format",
                "json",
            ],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    return json.loads(out)["services"]


def seconds(v, default):
    """A compose duration ('1m30s', '5s', 3) in seconds."""
    if v is None:
        return default
    if isinstance(v, (int, float)):
        return float(v)
    total = 0.0
    for n, u in re.findall(r"([\d.]+)(ms|s|m|h)", v):
        total += float(n) * {"ms": 0.001, "s": 1, "m": 60, "h": 3600}[u]
    return total


def probe_of(hc):
    """Compose healthcheck -> k8s startupProbe fields (exec)."""
    if not hc or hc.get("disable"):
        return None
    test = hc.get("test") or []
    if not test or test[0] == "NONE":
        return None
    if test[0] == "CMD":
        cmd = list(test[1:])
    elif test[0] == "CMD-SHELL":
        cmd = ["sh", "-c", test[1].replace("$$", "$")]
    else:
        cmd = ["sh", "-c", " ".join(test)]
    period = max(1, math.ceil(seconds(hc.get("interval"), 30)))
    timeout = max(1, math.ceil(seconds(hc.get("timeout"), 30)))
    retries = int(hc.get("retries") or 3)
    start = seconds(hc.get("start_period"), 0)
    # Compose: failures during start_period do not count, then `retries` do.
    threshold = max(1, math.ceil(start / period) + retries)
    return {
        "command": cmd,
        "periodSeconds": period,
        "timeoutSeconds": timeout,
        "failureThreshold": threshold,
    }


def ports_of(svc):
    ports = []
    for p in svc.get("expose") or []:
        ports.append(int(str(p).split("/")[0]))
    for p in svc.get("ports") or []:
        ports.append(
            int(
                p["target"]
                if isinstance(p, dict)
                else str(p).split(":")[-1].split("/")[0]
            )
        )
    hc = (svc.get("healthcheck") or {}).get("test") or []
    for m in re.finditer(r"(?:localhost|127\.0\.0\.1):(\d+)", " ".join(map(str, hc))):
        ports.append(int(m.group(1)))
    out = []
    for p in ports:
        if p not in out:
            out.append(p)
    return out


def mib(n):
    return f"{max(1, math.ceil(n / 1048576))}Mi"


def deps_of(svc):
    d = svc.get("depends_on") or {}
    if isinstance(d, list):
        return {k: {"condition": "service_started"} for k in d}
    return d


def split_services(task_dir):
    """-> (main, [(name, svc)] in dependency order, or ([], ...) for a single-service task)."""
    svcs = compose_config(task_dir)
    main = svcs.pop(MAIN, {})
    order, seen = [], set()

    def visit(n):
        if n in seen:
            return
        seen.add(n)
        for d in deps_of(svcs[n]):
            if d in svcs:
                visit(d)
        order.append(n)

    for n in svcs:
        visit(n)
    return main, [(n, svcs[n]) for n in order]


def image_name(task, svc):
    return f"{BENCH}-{task}--{svc}"


def build_profile(task_dir, task):
    """The chart/compose-facing description of one task's services."""
    main, svcs = split_services(task_dir)
    if not svcs:
        return None
    completed = {
        d
        for s in [main] + [v for _, v in svcs]
        for d, c in deps_of(s).items()
        if c.get("condition") == "service_completed_successfully"
    }
    names = [n for n, _ in svcs]
    seen_ports = {}
    services = {}
    forward = []
    netns = main.get("network_mode") or ""
    netns_target = netns.split(":", 1)[1] if netns.startswith("service:") else None
    for n, s in svcs:
        if s.get("network_mode") and s["network_mode"] != "default":
            die(f"{task}/{n}: network_mode {s['network_mode']!r} is not supported")
        ports = ports_of(s)
        for p in ports:
            if p in RESERVED_PORTS:
                die(f"{task}/{n}: port {p} is the pod's {RESERVED_PORTS[p]}")
            if p in seen_ports and seen_ports[p] != n:
                die(
                    f"{task}: {n} and {seen_ports[p]} both use port {p}; one pod shares a network namespace"
                )
            seen_ports[p] = n
        after_main = MAIN in deps_of(s)
        entry = {
            "image": image_name(task, n),
            "kind": "init" if n in completed else "sidecar",
            # depends on main (the runner): cannot gate the runner's start, so it runs
            # as a regular container and the runner waits for its port itself
            "afterMain": after_main,
            # `config` re-escapes `$` as `$$`; k8s takes the literal
            "args": [str(a).replace("$$", "$") for a in (s.get("command") or [])],
            "env": [
                {"name": k, "value": str(v).replace("$$", "$")}
                for k, v in (s.get("environment") or {}).items()
            ],
            "ports": ports,
            "probe": None if n in completed else probe_of(s.get("healthcheck")),
            "dependsOn": sorted(d for d in deps_of(s) if d in names),
        }
        if s.get("shm_size"):
            entry["shmSize"] = mib(int(s["shm_size"]))
        if s.get("cpus"):
            entry["cpus"] = float(s["cpus"])
        if s.get("cap_add"):
            entry["capAdd"] = list(s["cap_add"])
        services[n] = entry
        if n == netns_target and ports:
            forward += [{"host": n, "port": p} for p in ports]
    prof = {
        "hosts": [MAIN] + names,
        # dependency order: a native sidecar is held until the previous one is healthy
        "order": names,
        "services": services,
        "forward": forward,
    }
    return prof


def main_meta(task_dir, task, prof):
    """What the runner needs about upstream's `main` (baked into /.meta)."""
    main, _ = split_services(task_dir)
    env = {k: str(v) for k, v in (main.get("environment") or {}).items()}
    ports = {p for s in prof["services"].values() for p in s["ports"]}
    hidden = {}
    if EDGE_PORT in ports:
        hidden["EDGE_LISTEN"] = EDGE_MOVED_TO
    waits = []
    for n, s in prof["services"].items():
        if s["kind"] == "sidecar" and s["afterMain"]:
            waits += [{"host": n, "port": p} for p in s["ports"][:1]]
    return {
        "env": env,
        "hidden": hidden,
        "healthcheck": main.get("healthcheck"),
        "capAdd": main.get("cap_add") or [],
        "wait": waits,
    }


# ------------------------------------------------------------ task.toml: collect


def collect_plan(task_toml, services):
    """Split upstream's collect commands / artifacts by where they run.

    Service-less commands and `service = "main"` ones run in the runner; the others in
    their sidecar. Order is kept (live-database-cutover finalizes the customer through
    `main` before it collects the customer's results)."""
    t = tomllib.load(open(task_toml, "rb"))
    seq = []
    for c in t.get("verifier", {}).get("collect", []):
        svc = c.get("service")
        if svc is None:
            continue  # build.sh's own service-less path (git diff patch), unchanged
        if svc != MAIN and svc not in services:
            die(f"collect names unknown service {svc!r}")
        seq.append(
            {
                "service": svc,
                "command": c["command"],
                "timeout": int(c.get("timeout_sec", 60)),
            }
        )
    arts = {}
    for a in t.get("artifacts", []):
        if isinstance(a, dict) and a.get("service") not in (None, MAIN):
            if a["service"] not in services:
                die(f"artifact names unknown service {a['service']!r}")
            arts.setdefault(a["service"], []).append(a["source"])
    return seq, arts


# ------------------------------------------------------------------- build side


def sh(*args, **kw):
    return subprocess.run(args, check=True, **kw)


def inspect(img, fmt):
    out = subprocess.run(
        ["docker", "image", "inspect", "--format", fmt, img],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    return json.loads(out)


def build_images(task_dir, task, repo, tag, workdir, collect_seq, svc_arts):
    main, svcs = split_services(task_dir)
    del main
    prof = build_profile(task_dir, task)
    completed = {n for n, s in prof["services"].items() if s["kind"] == "init"}
    for n, s in svcs:
        ref = f"{repo}--{n}:{tag}"
        base = f"localhost/tbench4-sc-base:{task}--{n}"
        if s.get("build"):
            b = s["build"]
            args = [
                "docker",
                "build",
                "--provenance=false",
                "--sbom=false",
                "-t",
                base,
                "-f",
                os.path.join(b["context"], b.get("dockerfile") or "Dockerfile"),
            ]
            for k, v in (b.get("args") or {}).items():
                args += ["--build-arg", f"{k}={v}"]
            if b.get("target"):
                args += ["--target", b["target"]]
            sh(*args, b["context"])
        elif s.get("image"):
            sh("docker", "pull", s["image"])
            sh("docker", "tag", s["image"], base)
        else:
            die(f"{task}/{n}: neither build nor image")
        if n in completed:
            # run-to-completion (seeder): no collect agent, the image as built
            envs = [
                f"ENV {k}={json.dumps(str(v))}"
                for k, v in (s.get("environment") or {}).items()
            ]
            # always a derived image: the release workflow requires every service image to
            # carry eval.input-hash, which an unwrapped image would not
            labels = [
                'LABEL eval.type="benchmark-sidecar"',
                f'LABEL eval.benchmark.name="{BENCH}"',
                f'LABEL eval.sidecar.task="{task}"',
                f'LABEL eval.sidecar.service="{n}"',
            ]
            if os.environ.get("EVAL_INPUT_HASH"):
                labels.append(
                    f'LABEL eval.input-hash="{os.environ["EVAL_INPUT_HASH"]}"'
                )
            ictx = os.path.join(workdir, f"sc-{n}")
            os.makedirs(ictx, exist_ok=True)
            with open(os.path.join(ictx, "Dockerfile"), "w") as f:
                f.write("\n".join([f"FROM {base}"] + envs + labels) + "\n")
            sh("docker", "build", "--provenance=false", "--sbom=false", "-t", ref, ictx)
            print(f"[sidecars] image: {ref}", flush=True)
            continue
        ctx = os.path.join(workdir, f"sc-{n}")
        os.makedirs(os.path.join(ctx, "collect"), exist_ok=True)
        for src, dst in (("collect-agent.sh", "collect-agent"),):
            with (
                open(os.path.join(HERE, src), "rb") as f,
                open(os.path.join(ctx, dst), "wb") as g,
            ):
                g.write(f.read())
        idx = 0
        for i, c in enumerate(collect_seq):
            if c["service"] == n:
                open(os.path.join(ctx, "collect", f"{i}.sh"), "w").write(
                    c["command"] + "\n"
                )
                idx += 1
        open(os.path.join(ctx, "collect", "artifacts"), "w").write(
            "".join(p + "\n" for p in svc_arts.get(n, []))
        )
        ep = inspect(base, "{{json .Config.Entrypoint}}") or []
        cmd = inspect(base, "{{json .Config.Cmd}}") or []
        run_as = inspect(base, "{{json .Config.User}}") or ""
        df = (
            [
                f"FROM {base}",
                "COPY --chmod=755 collect-agent /usr/local/bin/tbench-collect-agent",
                "COPY collect/ /usr/local/share/tbench/collect/",
                f"ENV TBENCH_SERVICE={n}",
            ]
            + (
                [f"ENV TBENCH_RUN_AS={run_as}"]
                if run_as not in ("", "0", "root")
                else []
            )
            + [
                # the service's own environment travels with the image (the compose
                # file and the chart carry only what differs), so fixture values
                # from the upstream compose are not duplicated in this repo's compose.yaml
                f"ENV {k}={json.dumps(str(v))}"
                for k, v in (s.get("environment") or {}).items()
            ]
            + [
                "ENTRYPOINT "
                + json.dumps(["/usr/local/bin/tbench-collect-agent"] + ep),
                "CMD " + json.dumps(cmd),
                'LABEL eval.type="benchmark-sidecar"',
                f'LABEL eval.benchmark.name="{BENCH}"',
                f'LABEL eval.sidecar.task="{task}"',
                f'LABEL eval.sidecar.service="{n}"',
            ]
        )
        if os.environ.get("EVAL_INPUT_HASH"):
            df.append(f'LABEL eval.input-hash="{os.environ["EVAL_INPUT_HASH"]}"')
        open(os.path.join(ctx, "Dockerfile"), "w").write("\n".join(df) + "\n")
        sh("docker", "build", "--provenance=false", "--sbom=false", "-t", ref, ctx)
        print(f"[sidecars] image: {ref}", flush=True)


def write_meta(task_dir, task, env_image, meta):
    prof = build_profile(task_dir, task)
    if prof is None:
        return None
    mm = main_meta(task_dir, task, prof)
    seq, arts = collect_plan(os.path.join(task_dir, "task.toml"), prof["services"])
    # --- runner start (task-start.sh reads these)
    envf = dict(mm["env"])
    envf.update(mm["hidden"])
    open(os.path.join(meta, "main-env"), "w").write(
        "".join(f"{k}={shlex.quote(v)}\n" for k, v in envf.items())
    )
    open(os.path.join(meta, "agent-env-names"), "w").write(" ".join(mm["env"]) + "\n")
    ep = inspect(env_image, "{{json .Config.Entrypoint}}") or []
    if ep:
        open(os.path.join(meta, "main-entrypoint"), "w").write(
            " ".join(shlex.quote(a) for a in ep) + "\n"
        )
        open(os.path.join(meta, "main-entrypoint-user"), "w").write(
            MAIN_ENTRYPOINT_USER.get(task, "root") + "\n"
        )
    open(os.path.join(meta, "main-cap-add"), "w").write(" ".join(mm["capAdd"]) + "\n")
    hc = mm["healthcheck"]
    if hc and hc.get("test") and hc["test"][0] != "NONE":
        t = hc["test"]
        cmd = (
            t[1].replace("$$", "$")
            if t[0] == "CMD-SHELL"
            else " ".join(shlex.quote(a) for a in t[1:])
        )
        open(os.path.join(meta, "main-healthcheck"), "w").write(cmd + "\n")
        open(os.path.join(meta, "main-health-params"), "w").write(
            f"{int(seconds(hc.get('interval'), 30))} {int(hc.get('retries') or 3)} "
            f"{int(seconds(hc.get('start_period'), 0))}\n"
        )
    open(os.path.join(meta, "wait"), "w").write(
        "".join(f"{w['host']} {w['port']}\n" for w in mm["wait"])
    )
    open(os.path.join(meta, "forward"), "w").write(
        "".join(f"{f['host']} {f['port']}\n" for f in prof["forward"])
    )
    # --- collect (task-collect.sh): a sequence of runner-local and sidecar steps
    steps = []
    local_dir = os.path.join(meta, "collect.d")
    os.makedirs(local_dir, exist_ok=True)
    for i, c in enumerate(seq):
        if c["service"] == MAIN:
            open(os.path.join(local_dir, f"{i}.sh"), "w").write(c["command"] + "\n")
            steps.append(f"L {i} {c['timeout']}")
        else:
            steps.append(f"S {c['service']} {i} {c['timeout']}")
    open(os.path.join(meta, "collect.seq"), "w").write("".join(s + "\n" for s in steps))
    open(os.path.join(meta, "pack.svc"), "w").write("".join(s + "\n" for s in arts))
    stoppable = [n for n, s in prof["services"].items() if s["kind"] == "sidecar"]
    open(os.path.join(meta, "stop.svc"), "w").write(
        "".join(s + "\n" for s in stoppable)
    )
    for f in ("task-start.sh", "task-collect.sh", "ptracer-any.py"):
        with (
            open(os.path.join(HERE, f), "rb") as a,
            open(os.path.join(meta, f), "wb") as b,
        ):
            b.write(a.read())
    return prof, seq, arts


# -------------------------------------------------------------------- render side


def yaml_dump(v, ind=0):
    """A small YAML emitter (JSON scalars are valid YAML)."""
    pad = "  " * ind
    if isinstance(v, dict):
        if not v:
            return "{}"
        out = []
        for k, x in v.items():
            if (
                isinstance(x, dict)
                and x
                or (
                    isinstance(x, list)
                    and x
                    and any(isinstance(i, (dict, list)) for i in x)
                )
            ):
                out.append(f"{pad}{k}:\n{yaml_dump(x, ind + 1)}")
            else:
                out.append(f"{pad}{k}: {yaml_dump(x, ind + 1)}")
        return "\n".join(out)
    if isinstance(v, list):
        if not v:
            return "[]"
        if all(not isinstance(x, (dict, list)) for x in v):
            return "[" + ", ".join(json.dumps(x) for x in v) + "]"
        out = []
        for x in v:
            body = yaml_dump(x, ind + 1).split("\n")
            out.append(f"{pad}- {body[0].lstrip()}")
            out += body[1:]
        return "\n".join(out)
    return json.dumps(v)


def compose_service(task, name, s, raw):
    """One generated compose service, mirroring the k8s pod's behaviour."""
    key = f"{task}--{name}"
    svc = {
        "image": "${EVAL_REGISTRY:-ghcr.io/exgentic}/evals/" + s["image"] + ":latest",
        "profiles": [task],
        "networks": {"internal": {"aliases": [name]}},
        "volumes": ["sidecar-io:/sidecar-io"],
        "deploy": {
            "resources": {"limits": {"cpus": str(s.get("cpus", 2)), "memory": "4G"}}
        },
    }
    if s["kind"] == "sidecar":
        svc["user"] = "0"
    if raw.get("command"):
        svc["command"] = [str(a) for a in raw["command"]]
    # (the service's image carries its environment, see build_images)
    if raw.get("healthcheck") and not s["afterMain"]:
        # (not for a service that depends on `main`: it is healthy only once the runner's
        # entrypoint has started the server, so `up --wait` would wait for ever; the runner
        # waits for its port instead)
        hc = {k: v for k, v in raw["healthcheck"].items() if v is not None}
        svc["healthcheck"] = hc
    if s.get("shmSize"):
        svc["shm_size"] = raw["shm_size"]
    if s["kind"] == "init":
        svc["restart"] = "no"
    deps = {}
    for d in raw_deps(raw):
        if d == MAIN:
            continue
        deps[f"{task}--{d}"] = {"condition": raw_deps(raw)[d]["condition"]}
    if deps:
        svc["depends_on"] = deps
    return key, svc


def raw_deps(raw):
    return deps_of(raw)


def render(tasks_root, tasks):
    chart = {}
    gen = {}
    for task in tasks:
        td = os.path.join(tasks_root, "tasks", task)
        prof = build_profile(td, task)
        if prof is None:
            die(f"{task} has no extra services")
        # carry the upstream collect/artifact shape so the chart can see it too
        _, svcs = split_services(td)
        raw = dict(svcs)
        seq, arts = collect_plan(os.path.join(td, "task.toml"), prof["services"])
        prof["collects"] = [
            {"service": c["service"], "timeout": c["timeout"]} for c in seq
        ]
        prof["artifactServices"] = sorted(arts)
        chart[task] = prof
        for n, s in prof["services"].items():
            k, v = compose_service(task, n, s, raw[n])
            gen[k] = v
    return chart, gen


def splice(path, begin, end, body):
    text = open(path).read()
    a, b = text.index(begin), text.index(end)
    new = text[: a + len(begin)] + "\n" + body.rstrip("\n") + "\n" + text[b:]
    open(path, "w").write(new)


def cmd_render(tasks_root):
    tasks = [
        ln.strip()
        for ln in open(os.path.join(HERE, "tasks.txt"))
        if ln.strip() and not ln.startswith("#")
    ]
    chart, gen = render(tasks_root, tasks)
    bench = os.path.dirname(HERE)
    cp = os.path.join(bench, "..", "_chart", "pod-sidecars", f"{BENCH}.json")
    os.makedirs(os.path.dirname(cp), exist_ok=True)
    open(cp, "w").write(json.dumps(chart, indent=2, sort_keys=True) + "\n")
    comp = os.path.join(bench, "compose.yaml")
    svc_body = yaml_dump({"services": gen}, 0)
    splice(
        comp,
        "# >>> generated sidecar services (sidecars/gen.py render)",
        "# <<< generated sidecar services",
        "\n".join(svc_body.split("\n")[1:]),
    )
    deps = {
        f"{t}--{n}": {
            "condition": s_cond(chart[t]["services"][n], chart[t]["services"]),
            "required": False,
        }
        for t in chart
        for n, s in chart[t]["services"].items()
        if not s["afterMain"]
    }
    splice(
        comp,
        "# >>> generated runner depends_on (sidecars/gen.py render)",
        "# <<< generated runner depends_on",
        "\n".join("      " + ln for ln in yaml_dump(deps, 0).split("\n")),
    )
    print(
        f"[sidecars] wrote {os.path.relpath(cp)} and compose.yaml ({len(gen)} services, {len(chart)} tasks)"
    )


def s_cond(s, services):
    return (
        "service_completed_successfully" if s["kind"] == "init" else "service_healthy"
    )


def cmd_build(argv):
    task_dir, task, repo, tag, env_image, meta = argv
    got = write_meta(task_dir, task, env_image, meta)
    if got is None:
        return
    prof, seq, arts = got
    with tempfile.TemporaryDirectory() as w:
        build_images(task_dir, task, repo, tag, w, seq, arts)


def main(argv):
    if len(argv) >= 2 and argv[0] == "build":
        cmd_build(argv[1:])
    elif len(argv) == 2 and argv[0] == "render":
        cmd_render(argv[1])
    else:
        die(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
