{{/*
Effective values = chart defaults / --set overrides (.Values) with the selected
benchmark's preset overlaid. The benchmark is named via `--set benchmark=<x>`;
its bespoke topology (sidecars, resources, extra manifests) lives in
`presets/<x>.yaml` inside the chart, loaded here so a `helm template` of the
packaged chart needs no external file. Standard benchmarks have no preset —
`.Files.Get` returns "" → empty overlay → the chart defaults apply unchanged.
Presets only set structural keys; the per-run axes (agent/task/model/…) come
from --set and are never in a preset, so preset-wins is safe — a native-harness
benchmark's `agent: native` is structural (benchmarks/RULES.md 12b).
*/}}
{{- define "eval.values" -}}
{{- $name := required "benchmark is required (--set benchmark=<x>)" .Values.benchmark -}}
{{- $preset := .Files.Get (printf "presets/%s.yaml" $name) | fromYaml | default dict -}}
{{- /* Per-task environment (rule 24f): the benchmark bakes one eval image per
       task, so its runner is evals/<b>-<task>--<a>. Resolved HERE from the chart's
       own committed set, not from a `--set perTask=` every caller has to remember:
       rules 1 and 24h mean `helm template --set benchmark=<x> --set task=<id>` must
       be right on its own, from the packaged chart, with no eval-containers checkout
       in sight. Callers that forgot it silently rendered the shared-env image name
       for a per-task benchmark and got an ImagePullBackOff with nothing to read.
       per-task.json is derived from the benchmarks' `eval.benchmark.env="per-task"`
       labels; cli/tests/cli_conformance.rs asserts the two agree. It merges after
       the preset because that label is the truth — nothing may declare a per-task
       benchmark shared-env. */ -}}
{{- $perTask := .Files.Get "per-task.json" | default "[]" | fromJsonArray -}}
{{- $env := has $name $perTask | ternary (dict "perTask" true) dict -}}
{{- /* `dataset: true` means "run the whole thing" without the caller having to
       know how big it is. Same reasoning as perTask, same shape: the size is a
       property of the benchmark, so the chart holds it, and every launcher gets
       the same number from one render. Each wrapper used to read the benchmark
       image's `eval.benchmark.tasks` label through its own transport — oc through
       an imagestream, kind through a local `docker image inspect` — which meant a
       dry run resolved nothing and rendered a non-Indexed Job, and the CLI, having
       neither transport, could not run a dataset at all.
       dataset-sizes.json is derived from those same labels;
       cli/tests/cli_conformance.rs asserts the two agree. An explicit
       `--set datasetSize=` still wins — running part of a dataset is a launch
       decision, and only the size is the benchmark's. */ -}}
{{- if and .Values.dataset (not .Values.datasetSize) -}}
{{- $sizes := .Files.Get "dataset-sizes.json" | default "{}" | fromJson -}}
{{- $size := index $sizes $name -}}
{{- if not $size -}}
{{- fail (printf "dataset=true, but the chart has no size for %s: it is not in dataset-sizes.json, which is derived from the benchmarks' `LABEL eval.benchmark.tasks`. Give the number with --set datasetSize=<n>." $name) -}}
{{- end -}}
{{- $env = merge $env (dict "datasetSize" $size) -}}
{{- end -}}
{{- /* `timeout` is the one preset key an operator MUST be able to override per run:
       the right agent budget is a property of the model, not the benchmark (deepswe
       wants 90 min for gpt-5.5 and 8h for GLM-5.2 / claude-sonnet-5). Every other
       preset key is structural topology that --set has no business changing, so the
       preset still wins there. Without this, `--set timeout=` was silently ignored
       for any benchmark carrying a preset: the rendered EVAL_TIMEOUT kept the preset
       value, so the override looked applied but was not.
       Written as a single mergeOverwrite chain (not a $merged variable + `set`) so
       this define's output stays byte-identical in shape to what callers already
       parse as YAML — an intermediate variable changed how empty string values
       survived the round-trip and broke `helm lint`. */ -}}
{{- $over := empty .Values.timeoutOverride | ternary dict (dict "timeout" (.Values.timeoutOverride | toString)) -}}
{{- if not (empty .Values.memoryOverride) -}}
{{- $over = mergeOverwrite $over (dict "resources" (dict "limits" (dict "memory" (.Values.memoryOverride | toString)))) -}}
{{- end -}}
{{- if not (empty .Values.storageOverride) -}}
{{- $over = mergeOverwrite $over (dict "resources" (dict "limits" (dict "ephemeral-storage" (.Values.storageOverride | toString)))) -}}
{{- end -}}
{{- /* A run's idleTimeout wins over a preset's, like timeout. A whole number goes
       as a string, since a merge skips a 0 and would keep the preset's; a
       fractional one stays a float, for job.yaml to refuse. */ -}}
{{- $it := .Values.idleTimeout -}}
{{- if and (not (kindIs "invalid" $it)) (ne (toString $it) "") -}}
{{- if or (kindIs "int64" $it) (kindIs "int" $it) (and (kindIs "float64" $it) (eq (float64 (int64 $it)) $it)) -}}
{{- $it = int64 $it | toString -}}
{{- end -}}
{{- $over = mergeOverwrite $over (dict "idleTimeout" $it) -}}
{{- end -}}
{{- /* A preset's runnerExtraEnv adds to the caller's, merged by name with the
       caller winning: a list merge replaces, which dropped a run's own upstream
       and key, and a repeated name is rejected by server-side apply. */ -}}
{{- with $preset.runnerExtraEnv -}}
{{- $caller := $.Values.runnerExtraEnv | default list -}}
{{- $names := list -}}
{{- range $caller }}{{ $names = append $names .name }}{{ end -}}
{{- $env := list -}}
{{- range . }}{{ if not (has .name $names) }}{{ $env = append $env . }}{{ end }}{{ end -}}
{{- $over = mergeOverwrite $over (dict "runnerExtraEnv" (concat $env $caller)) -}}
{{- end -}}
{{- mergeOverwrite (deepCopy .Values) $preset $env $over | toYaml -}}
{{- end -}}

{{/* The runner's clean model name: the last segment of the <provider>/<model>
     handle (openai/gpt-5.4 → gpt-5.4). The AGENT gets this — some agent CLIs
     reject a provider-prefixed name — while the gateway gets the full handle
     for routing, and the k8s label gets it too (label values forbid `/` and cap
     at 63 chars, so they can't carry a handle). The RESULTS PATH is the one
     place that needs the whole handle, and it takes it from `outputSubPath`,
     which the caller slugs. */}}
{{- define "eval.modelLabel" -}}{{ .model | splitList "/" | last }}{{- end -}}

{{/* Shared labels: benchmark/agent/model, sweep-id + Kueue queue only when set.
     `task` is dropped for a dataset eval (every index shares the Job). */}}
{{- define "eval.labels" -}}
benchmark: {{ required "benchmark is required (--set benchmark=<x>)" .Values.benchmark }}
agent: {{ .Values.agent }}
model: {{ include "eval.modelLabel" .Values | quote }}
{{- if not .Values.datasetSize }}
task: {{ include "eval.taskLabel" (toString .Values.task) | quote }}
{{- end }}
{{- with .Values.sweepId }}
sweep-id: {{ . | quote }}
{{- end }}
{{- with .Values.queueName }}
kueue.x-k8s.io/queue-name: {{ . | quote }}
{{- end }}
{{- end -}}

{{/* eval.jobName — the Job's metadata.name, guaranteed to be a legal DNS-1123
     name (<=63 chars). A per-task benchmark's task id can be long (DeepSWE's
     `dynamodb-toolbox-conditional-attribute-requirements` yields a 73-char name),
     and kubectl rejects the object outright — the render succeeds and the apply
     fails, which reads like a cluster problem rather than a naming one. Long
     names are truncated and suffixed with an 8-char sha1 of the full name, so the
     mapping stays deterministic and collision-safe. `trimAll "-."` keeps the
     truncation from ending on a separator, which DNS-1123 also forbids.

     A dataset (Indexed) Job has less room: each pod's hostname is
     `<name>-<index>`, a DNS label of at most 63, and the API server refuses the
     Job whose last one, `-<datasetSize-1>`, would not fit (#904). So its bound is
     63 less that suffix, and a name past it is cut to leave room for the hash.

     Call this; never restate it. The name is an interface — a launcher finds
     the Job it just applied by name (the dashboard does, to own the run's
     API-token Secret) — so a second copy of the rule is a copy that can stop
     agreeing with the mirrors outside this chart. tests/static/policy/helm/
     jobname.rego gates the rendered name for exactly that. */}}
{{/* eval.outputVolume — where /output goes, and a refusal to guess.

     With no outputVolume the only sane default is an emptyDir, which the kubelet
     deletes with the pod: the Job goes green and every result.json, log and trace
     it produced is gone, with nothing in the exit code to say so. That is exactly
     right for a plumbing smoke test and exactly wrong for an eval, and only the
     caller knows which this is — so ask instead of defaulting to the lossy one.

     `--set ephemeral=true` is the smoke test. Anything else supplies a volume. */}}
{{- define "eval.outputVolume" -}}
{{- if .outputVolume -}}
{{- .outputVolume | toYaml -}}
{{- else if .ephemeral -}}
emptyDir: {}
{{- else -}}
{{- fail "no outputVolume: this run's results would go to an emptyDir, which the kubelet deletes with the pod — the Job would go green and every result.json, log and trace would be gone. Set outputVolume (e.g. --set outputVolume.persistentVolumeClaim.claimName=<claim>, or --set outputVolume.hostPath.path=/some/dir), or say the results do not matter with --set ephemeral=true." -}}
{{- end -}}
{{- end -}}

{{/* eval.taskLabel — the task id as a legal label VALUE: at most 63 chars of
     [A-Za-z0-9_.-], beginning and ending alphanumeric. A per-task id can be far
     longer (SWE-bench Pro's `instance_<org>__<repo>-<sha>-v<sha>` ids run 69-120
     chars), and the API server then rejects the Job outright, so no task of that
     benchmark can start. A long id keeps its first 54 chars plus an 8-char sha1 of
     the whole id, as eval.jobName does. A label is a selector, not a record: the
     full id stays in EVAL_TASK_ID and in the results path. */}}
{{- define "eval.taskLabel" -}}
{{- $s := trimAll "-._" (regexReplaceAll "[^A-Za-z0-9_.-]+" . "-") -}}
{{- if gt (len $s) 63 -}}
{{- printf "%s-%s" (trimAll "-._" (trunc 54 $s)) (sha1sum . | trunc 8) -}}
{{- else -}}
{{- $s -}}
{{- end -}}
{{- end -}}

{{- define "eval.jobName" -}}
{{- /* toString on every axis: an un-set value is nil, and printf renders that as
       the literal `%!s(<nil>)` — a `%` cannot start a YAML token, so the Job
       would not parse at all rather than come out mis-named. */ -}}
{{- $raw := printf "%s-%s%s" (toString .benchmark) (toString .agent) (.nameSuffix | default "") -}}
{{- if not .datasetSize -}}
{{- $raw = printf "%s-%s-task-%s%s" (toString .benchmark) (toString .agent) (toString .task) (.nameSuffix | default "") -}}
{{- end -}}
{{- /* Sanitise, then bound. A per-task id carries whatever upstream called it —
       SWE-bench's `sympy__sympy-24066` has `_`, which RFC 1123 forbids — so the
       name is lowercased and every illegal run collapsed to `-` before length is
       considered. The hash is of $raw, not the sanitised form, so two ids that
       sanitise alike still get distinct names. */ -}}
{{- $s := trimAll "-." (regexReplaceAll "[^a-z0-9.-]+" (lower $raw) "-") -}}
{{- $max := 63 -}}
{{- if .datasetSize -}}
{{- $max = sub 63 (len (printf "-%d" (sub (int .datasetSize) 1))) | int -}}
{{- end -}}
{{- if gt (len $s) $max -}}
{{- printf "%s-%s" (trimAll "-." (trunc (sub $max 9 | int) $s)) (sha1sum $raw | trunc 8) -}}
{{- else -}}
{{- $s -}}
{{- end -}}
{{- end -}}

{{/* Image refs. Default to the nested registry path; when
     flatImages is set, compose the flat ImageStream name the OpenShift internal
     registry requires (no slashes) — lowercase, dots→dash, `--`→`-`. imageSuffix
     (e.g. "-test") selects isolated gateway+runner imagestreams so a test run
     never touches production images. An explicit *ImageRef override always wins.
     This is the ONLY place flattening lives. */}}
{{- define "eval.flat" -}}{{ . | lower | replace "." "-" | replace "--" "-" }}{{- end -}}
{{- define "eval.otelImage" -}}
{{- if .otelImage }}{{ .otelImage }}{{ else if .flatImages }}{{ .registry }}/core-otel:latest{{ else }}{{ .registry }}/core/otel:latest{{ end -}}
{{- end -}}
{{- define "eval.gatewayImage" -}}
{{- if .gatewayImageRef }}{{ .gatewayImageRef }}{{ else if .flatImages }}{{ .registry }}/{{ include "eval.flat" .gatewayImage }}{{ .imageSuffix }}:{{ .gatewayTag }}{{ else }}{{ .registry }}/models/{{ .gatewayImage }}:{{ .gatewayTag }}{{ end -}}
{{- end -}}
{{/* Per-task benchmarks bake one eval image per task → the runner is
     evals/<benchmark>-<task>--<agent>; shared-env benchmarks → evals/<benchmark>--<agent>.
     (benchmarks/RULES.md — eval-image naming.) */}}
{{- define "eval.runnerImage" -}}
{{- $ba := ternary (printf "%s-%s--%s" .benchmark .task .agent | lower) (printf "%s--%s" .benchmark .agent) (.perTask | default false) -}}
{{- if .runnerImageRef }}{{ .runnerImageRef }}{{ else if .flatImages }}{{ .registry }}/{{ include "eval.flat" $ba }}{{ .imageSuffix }}:{{ .runnerTag }}{{ else }}{{ .registry }}/evals/{{ $ba }}:{{ .runnerTag }}{{ end -}}
{{- end -}}

{{/* eval.verifierImage — the separate-verifier container (values `verifier`), named
     like the runner image with the agent swapped for `verifier`: the verifier does not
     depend on the agent, so one image serves every agent. */}}
{{- define "eval.verifierImage" -}}
{{- $ba := ternary (printf "%s-%s--verifier" .benchmark .task | lower) (printf "%s--verifier" .benchmark) (.perTask | default false) -}}
{{- if .verifier.imageRef }}{{ .verifier.imageRef }}{{ else if .flatImages }}{{ .registry }}/{{ include "eval.flat" $ba }}{{ .imageSuffix }}:{{ .runnerTag }}{{ else }}{{ .registry }}/evals/{{ $ba }}:{{ .runnerTag }}{{ end -}}
{{- end -}}

{{/* eval.podSidecarImage — one service of a multi-service task (values `podSidecars`),
     named like the verifier image with the service in place of `verifier`:
     evals/<benchmark>-<task>--<service>. Takes (dict "v" <values> "name" <service>). */}}
{{- define "eval.podSidecarImage" -}}
{{- $ba := printf "%s-%s--%s" .v.benchmark .v.task .name | lower -}}
{{- if .v.flatImages }}{{ .v.registry }}/{{ include "eval.flat" $ba }}{{ .v.imageSuffix }}:{{ .v.runnerTag }}{{ else }}{{ .v.registry }}/evals/{{ $ba }}:{{ .v.runnerTag }}{{ end -}}
{{- end -}}

{{/* eval.podSidecar — the container spec of one service. Takes
     (dict "v" <values> "name" <service> "sc" <entry> "native" <bool>). `native` puts a
     restartPolicy: Always and the compose healthcheck as a startupProbe, which is what
     holds the next container (and finally the runner) until the service is healthy. */}}
{{- define "eval.podSidecar" -}}
{{- $v := .v }}{{- $sc := .sc }}
- name: sc-{{ .name }}
  {{- if .native }}
  restartPolicy: Always
  {{- end }}
  image: {{ include "eval.podSidecarImage" (dict "v" $v "name" .name) }}
  imagePullPolicy: {{ $v.imagePullPolicy | default "IfNotPresent" }}
  {{- if $sc.args }}
  args: {{ toJson $sc.args }}
  {{- end }}
  {{- $env := $sc.env | default list }}
  {{- /* a regular container (not a native sidecar) has to end for the Job to complete */}}
  {{- if and (not .native) (eq $sc.kind "sidecar") }}{{ $env = append $env (dict "name" "TBENCH_EXIT_ON_STOP" "value" "1") }}{{ end }}
  {{- with $env }}
  env:
    {{- toYaml . | nindent 4 }}
  {{- end }}
  {{- if eq $sc.kind "sidecar" }}
  # The collect agent (sidecars/collect-agent.sh) writes into the shared volume, and
  # runs the collect commands as upstream's `docker exec` did: as root.
  securityContext:
    runAsUser: 0
  {{- end }}
  {{- $res := deepCopy $v.podSidecars.resources }}
  {{- with index ($v.podSidecars.resourcesByService | default dict) .name }}{{ $res = mergeOverwrite $res . }}{{ end }}
  {{- if $sc.cpus }}{{ $_ := set $res.limits "cpu" (toString $sc.cpus) }}{{ $_ := set $res.requests "cpu" (toString $sc.cpus) }}{{ end }}
  resources:
    {{- toYaml $res | nindent 4 }}
  {{- if and .native $sc.probe }}
  startupProbe:
    exec: { command: {{ toJson $sc.probe.command }} }
    periodSeconds: {{ $sc.probe.periodSeconds }}
    timeoutSeconds: {{ $sc.probe.timeoutSeconds }}
    failureThreshold: {{ $sc.probe.failureThreshold }}
  {{- end }}
  {{- if or (eq $sc.kind "sidecar") $sc.shmSize }}
  volumeMounts:
    {{- if eq $sc.kind "sidecar" }}
    - { name: sidecar-io, mountPath: /sidecar-io }
    {{- end }}
    {{- if $sc.shmSize }}
    - { name: shm-{{ .name }}, mountPath: /dev/shm }
    {{- end }}
  {{- end }}
{{- end -}}

{{/* eval.outputRoot — where this run writes.

     The prefix is the caller's. runs/<benchmark>/<agent>/<model> is the shape the
     dashboard reads, deploy/kind uses its own, a bare `helm template` may pass
     none — the chart imposes no layout, because a layout is a reader's model and
     readers differ. What it offers is the leaf: pass `runId` and it is appended,
     so a caller gets a per-run directory without composing one.

     Offered, not required, because the chart cannot check the thing that matters.
     It sees one render; it cannot see whether this id differs from the last run's,
     and a `--set runId=fixed` would satisfy any check it could make while
     colliding every time. Uniqueness is the caller's to hold, and it is proven
     where it is decidable: tests/e2e/cluster-contract.sh runs one combo twice and
     asserts both results survive, and tests/static/deploy-scripts.sweep.sh asserts
     each launcher's rendered path differs between two invocations. */}}
{{- define "eval.outputRoot" -}}
{{- $parts := list -}}
{{- with .outputSubPath }}{{- $parts = append $parts . -}}{{- end -}}
{{- with .runId }}{{- $parts = append $parts (toString .) -}}{{- end -}}
{{- join "/" $parts -}}
{{- end -}}

{{/* eval.outputPath — this task's directory in the volume: the run root plus
     the one level the chart fills, an Indexed run's completion index or the
     task id (.agents/output/RULES.md rule 11). Empty when ephemeral. */}}
{{- define "eval.outputPath" -}}
{{- with include "eval.outputRoot" . -}}
{{ . }}/{{ if $.datasetSize }}$(JOB_COMPLETION_INDEX){{ else }}{{ $.task }}{{ end }}
{{- end -}}
{{- end -}}

{{/* eval.outputMount — the task directory at /output (the runner) or, with
     `sub`, one of its halves (otelcol writes traces.jsonl into model/). A mount
     with no path at all is the ephemeral case; there is nothing to keep apart.
     Called with (dict "v" $v) or (dict "v" $v "sub" "model"). */}}
{{- define "eval.outputMount" -}}
{{- $path := include "eval.outputPath" .v -}}
{{- if and (not $path) (not .v.ephemeral) -}}
{{- fail "no outputSubPath or runId: the mount would be the volume root, and the runner empties the directory it is given — every earlier run on the volume would go with it. Pass --set runId=<id>, or --set outputSubPath=<path>, or --set ephemeral=true if the results do not matter." -}}
{{- end -}}
{{- $sub := .sub | default "" -}}
{{- $leaf := compact (list $path $sub) | join "/" -}}
- { name: output, mountPath: /output{{ with $sub }}/{{ . }}{{ end }}{{ with $leaf }}, subPathExpr: {{ . }}{{ end }} }
{{- end -}}
