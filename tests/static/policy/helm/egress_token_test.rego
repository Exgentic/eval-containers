# Unit tests for egress.rego's run-token rule (#861). Run with
# `conftest verify --policy tests/static/policy/helm`.
package main

import rego.v1

pod(init, containers) := {"kind": "Job", "metadata": {"name": "j"}, "spec": {"template": {"spec": {"initContainers": init, "containers": containers}}}}

edge := {"name": "edge", "env": [
	{"name": "EGRESS_TOKEN", "valueFrom": {"secretKeyRef": {"name": "run", "key": "token"}}},
	{"name": "HTTPS_PROXY", "value": "http://run:$(EGRESS_TOKEN)@egress:3128"},
]}

token_denied if {
	some msg in deny
	contains(msg, "egress token")
}

test_allows_the_token_in_the_edge if {
	not token_denied with input as pod([edge], [{"name": "runner"}])
}

test_denies_the_token_in_the_runner if {
	token_denied with input as pod([], [object.union(edge, {"name": "runner"})])
}

test_denies_a_proxy_carrying_the_token_elsewhere if {
	token_denied with input as pod([{"name": "otelcol", "env": [{"name": "HTTPS_PROXY", "value": "http://run:$(EGRESS_TOKEN)@egress:3128"}]}], [{"name": "runner"}])
}

test_allows_a_benchmarks_own_proxy if {
	not token_denied with input as pod([], [{"name": "runner", "env": [{"name": "HTTPS_PROXY", "value": "http://proxy:8080"}]}])
}
