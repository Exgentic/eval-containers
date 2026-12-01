# tests/static/policy/helm/credentials.rego — the eval pod mounts no
# ServiceAccount token: the runner executes code under test (#853).
package main

import rego.v1

# The eval runner Job: the one whose pod has the `runner` container
# (`pod_spec` is readiness.rego's).
is_eval_job if {
	input.kind == "Job"
	some c in object.get(pod_spec, "containers", [])
	c.name == "runner"
}

deny contains msg if {
	is_eval_job
	object.get(pod_spec, "automountServiceAccountToken", true) != false
	msg := sprintf(
		"Job/%s: the eval pod mounts a ServiceAccount token — code under test gets cluster credentials and client-go defaults to the pod's namespace (#853)",
		[object.get(input, ["metadata", "name"], "<unnamed>")],
	)
}
