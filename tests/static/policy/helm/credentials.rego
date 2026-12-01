# tests/static/policy/helm/credentials.rego — the eval pod carries no cluster
# credentials.
#
# The runner executes code under test: the agent's tools and the task's own
# tests. Kubernetes mounts the ServiceAccount token into every pod unless told
# not to, and with it any client-go program in the pod (helm, kubectl) treats
# the pod as in-cluster and defaults its namespace to the pod's. That failed
# DeepSWE's helm-unified-manifest-stream for every patch: its tests expect
# `default` (#853). Nothing in the pod calls the k8s API, so the token is never needed.
package main

import rego.v1

pod_spec := object.get(input, ["spec", "template", "spec"], {})

# The eval runner Job: the one whose pod has the `runner` container.
is_eval_job if {
	input.kind == "Job"
	some c in object.get(pod_spec, "containers", [])
	c.name == "runner"
}

deny contains msg if {
	is_eval_job
	object.get(pod_spec, "automountServiceAccountToken", true) != false
	msg := sprintf(
		"Job/%s: the eval pod mounts a ServiceAccount token — code under test gets cluster credentials and client-go defaults to the pod's namespace",
		[object.get(input, ["metadata", "name"], "<unnamed>")],
	)
}
