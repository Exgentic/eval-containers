# tests/static/policy/helm/jobname.rego — the Job name is an interface, so assert
# on it rather than trusting whichever template happens to produce it (#426).
#
# `eval.jobName` (_helpers.tpl) is the one definition; this gate holds whatever
# renders the name to the properties that definition exists to guarantee, so a
# second copy of the rule cannot quietly reappear and drift away from the
# launchers that mirror it.
#
# #426 was exactly that drift: the rule lived twice, and the copy nobody called
# had lost its `toString`, so an unset axis reached printf as nil and rendered
# the literal `%!s(<nil>)` — which, since `%` cannot start a YAML token, did not
# even parse. Hence the template-artifact rule below.
#
package main

import rego.v1

job_name := name if {
	input.kind == "Job"
	name := object.get(input, ["metadata", "name"], "")
}

# A name is required: k8s rejects the object, but the render succeeds, so the
# failure would otherwise surface at apply time as a cluster problem.
deny contains msg if {
	job_name == ""
	msg := "Job: rendered with an empty metadata.name"
}

# Unrendered template output in the name — `%!s(<nil>)`, `%!d(...)`, `<nil>` —
# means an axis reached printf as the wrong type. Go templates emit this
# silently; only the YAML parser (or the cluster) ever complains.
deny contains msg if {
	some artifact in ["%!", "<nil>"]
	contains(job_name, artifact)
	msg := sprintf(
		"Job/%s: name carries unrendered template output (%s) — an axis reached printf untyped (#426)",
		[job_name, artifact],
	)
}

# RFC 1123 bounds an object name at 63 characters. eval.jobName truncates to 54
# and appends an 8-char sha1 precisely so a long per-task id stays inside it; a
# name past the bound means that path was bypassed.
deny contains msg if {
	count(job_name) > 63
	msg := sprintf(
		"Job/%s: name is %d characters — RFC 1123 bounds it at 63, which eval.jobName truncates to hold",
		[job_name, count(job_name)],
	)
}

# RFC 1123 also fixes the alphabet: lowercase alphanumerics, `-` and `.`, and
# neither end a separator. Per-task ids arrive as upstream named them —
# SWE-bench's `sympy__sympy-24066`, mixed case — so this is the half of the
# contract that a raw id would break (#372).
deny contains msg if {
	not regex.match(`^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$`, job_name)
	job_name != ""
	msg := sprintf(
		"Job/%s: name is not an RFC 1123 subdomain — eval.jobName lowercases and collapses every illegal run to `-` (#372)",
		[job_name],
	)
}

# An Indexed Job's pods take the hostname `<name>-<index>`, and the API server
# refuses the Job whose LAST one (`<name>-<completions-1>`) is not a DNS-1123
# label: at most 63 of [a-z0-9-], so no dot. A dataset Job's name has that much
# less room; eval.jobName bounds it to leave it, and past it no pod starts (#904).
deny contains msg if {
	input.spec.completionMode == "Indexed"
	host := sprintf("%s-%d", [job_name, input.spec.completions - 1])
	not dns_label(host)
	msg := sprintf(
		"Job/%s: its last pod's hostname %s (%d characters) is not a DNS label of at most 63 [a-z0-9-], so the API server refuses this Indexed Job (#904)",
		[job_name, host, count(host)],
	)
}

dns_label(s) if {
	count(s) <= 63
	regex.match(`^[a-z0-9]([-a-z0-9]*[a-z0-9])?$`, s)
}
