"""Materialize LakeQA-mini at build time: tasks -> /tasks/all.jsonl, data lake -> /lake.

Tasks come from the upstream repo tarball at a pinned commit (BENCHMARK_VERSION).
The lake is every object under the dataset folders the mini tasks reference,
fetched anonymously from the public S3 bucket and laid out with the bucket's own
relative paths (/lake/datagov/<dataset>/..., /lake/wikipedia/<page>/...).

S3 has no revision for these objects, so the build pins the bucket listing: the
sha256 of the sorted "key<TAB>size<TAB>ETag" lines must equal LAKE_MANIFEST_SHA256.
A rewritten object gets a new ETag, so any content change fails the build. Each
download is then checked against its ETag (the MD5, or for a multipart upload
the MD5 of the part MD5s), so what lands in /lake is exactly what was pinned.

The lake is written in shards, one Dockerfile RUN (one image layer) each, to keep
every layer well under the registry's per-layer cap.

Usage:
  fetch_lake.py plan <repo-dir> <manifest-sha256> <shards> [<first-n-tasks>]
      writes /tasks/all.jsonl and the root-only plan /opt/lakeqa/manifest.tsv
  fetch_lake.py shard <i>
      downloads and verifies the objects the plan assigns to shard i

<first-n-tasks> builds a smaller dev image (the first N tasks and only their
dataset folders); the manifest pin applies to the full build only.
"""

import concurrent.futures as cf
import glob
import hashlib
import html
import json
import os
import re
import sys
import time
import urllib.parse
import urllib.request

BUCKET_URL = "https://lakeqa-yc4103-datalake.s3.amazonaws.com/"
SPLIT = "lakeqa_mini"
PLAN = "/opt/lakeqa/manifest.tsv"
PART_MIB = (8, 16, 32, 64, 128, 256, 512)  # multipart part sizes to try against an ETag


def natural_key(path):
    return [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", path)]


def get(url, tries=6):
    for i in range(tries):
        try:
            with urllib.request.urlopen(url, timeout=120) as r:
                return r.read()
        except Exception as e:  # noqa: BLE001 - retry any transient fetch error
            if i == tries - 1:
                raise
            print(f"retry {i + 1} {url}: {e}", file=sys.stderr)
            time.sleep(2 * (i + 1))


def list_prefix(prefix):
    """(key, size, etag) for every object under prefix (S3 XML-escapes keys)."""
    out, token = [], None
    while True:
        q = {"list-type": "2", "prefix": prefix}
        if token:
            q["continuation-token"] = token
        body = get(BUCKET_URL + "?" + urllib.parse.urlencode(q)).decode()
        for c in re.findall(r"<Contents>(.*?)</Contents>", body, re.S):
            key = html.unescape(re.search(r"<Key>(.*?)</Key>", c, re.S).group(1))
            size = int(re.search(r"<Size>(\d+)</Size>", c).group(1))
            etag = html.unescape(
                re.search(r"<ETag>(.*?)</ETag>", c, re.S).group(1)
            ).strip('"')
            out.append((key, size, etag))
        m = re.search(r"<NextContinuationToken>(.*?)</NextContinuationToken>", body)
        if not m:
            return out
        token = m.group(1)


def etag_ok(path, size, etag):
    """True if the file's content matches its S3 ETag."""
    if "-" not in etag:
        h = hashlib.md5()
        with open(path, "rb") as f:
            for b in iter(lambda: f.read(1 << 20), b""):
                h.update(b)
        return h.hexdigest() == etag
    parts = int(etag.split("-")[1])
    for mib in PART_MIB:
        ps = mib << 20
        if -(-size // ps) != parts:
            continue
        digests = []
        with open(path, "rb") as f:
            for b in iter(lambda: f.read(ps), b""):
                digests.append(hashlib.md5(b).digest())
        if hashlib.md5(b"".join(digests)).hexdigest() + f"-{parts}" == etag:
            return True
    return False


def plan(repo, want_sha, shards, first_n):
    files = sorted(glob.glob(f"{repo}/{SPLIT}/*/*.json"), key=natural_key)[:first_n]
    os.makedirs("/tasks", exist_ok=True)
    prefixes = set()
    with open("/tasks/all.jsonl", "w") as out:
        for f in files:
            t = json.load(open(f))
            rel = os.path.relpath(f, repo)
            out.write(
                json.dumps(
                    {
                        "id": rel,  # upstream task path, e.g. lakeqa_mini/k-1-d-1/task_1.json
                        "question_id": t["question_id"],
                        "problem": t["question"],
                        "answer": str(t["answer"]),
                    }
                )
                + "\n"
            )
            prefixes |= {"/".join(k.split("/")[:2]) + "/" for k in t["datasets_used"]}
    print(f"tasks={len(files)} dataset folders={len(prefixes)}")

    with cf.ThreadPoolExecutor(16) as ex:
        objects = sorted({o for r in ex.map(list_prefix, sorted(prefixes)) for o in r})
    listing = "".join(f"{k}\t{s}\t{e}\n" for k, s, e in objects)
    got_sha = hashlib.sha256(listing.encode()).hexdigest()
    total = sum(s for _, s, _ in objects)
    print(f"lake: {len(objects)} files, {total} bytes, manifest sha256 {got_sha}")
    if first_n is None and got_sha != want_sha:
        raise SystemExit(
            f"lake drifted: manifest sha256 {got_sha}, expected {want_sha}"
        )

    # Contiguous shards in key order, each about total/shards bytes.
    os.makedirs(os.path.dirname(PLAN), exist_ok=True)
    cap, shard, acc = total / shards, 0, 0
    with open(PLAN, "w") as out:
        for k, s, e in objects:
            if acc + s > cap * (shard + 1) and shard < shards - 1 and acc > 0:
                shard += 1
            acc += s
            out.write(f"{shard}\t{k}\t{s}\t{e}\n")
    os.chmod(PLAN, 0o600)


def download(item):
    key, size, etag = item
    dest = os.path.join("/lake", key)
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    for i in range(6):
        try:
            urllib.request.urlretrieve(BUCKET_URL + urllib.parse.quote(key), dest)
            if os.path.getsize(dest) != size:
                raise IOError(f"size {os.path.getsize(dest)} != {size}")
            if not etag_ok(dest, size, etag):
                raise IOError(f"content does not match ETag {etag}")
            os.chmod(dest, 0o444)
            return size
        except Exception as e:  # noqa: BLE001
            if i == 5:
                raise
            print(f"retry {i + 1} {key}: {e}", file=sys.stderr)
            time.sleep(2 * (i + 1))


def shard(i):
    rows = [line.rstrip("\n").split("\t") for line in open(PLAN)]
    mine = [(k, int(s), e) for sh, k, s, e in rows if int(sh) == i]
    with cf.ThreadPoolExecutor(16) as ex:
        got = sum(ex.map(download, mine))
    for d, _, _ in os.walk("/lake"):
        os.chmod(d, 0o555)
    print(
        f"shard {i}: {len(mine)} files, {got / 1e9:.2f} GB, every file checked against its ETag"
    )


def main():
    if sys.argv[1] == "plan":
        first_n = int(sys.argv[5]) if len(sys.argv) > 5 and sys.argv[5] else None
        plan(sys.argv[2], sys.argv[3], int(sys.argv[4]), first_n)
    elif sys.argv[1] == "shard":
        shard(int(sys.argv[2]))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
