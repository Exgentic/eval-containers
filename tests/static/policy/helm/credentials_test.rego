# Unit tests for the credentials policy. Run with
# `conftest verify --policy tests/static/policy/helm`.
package main

import rego.v1

eval_job(spec) := {"kind": "Job", "metadata": {"name": "j"}, "spec": {"template": {"spec": object.union({"containers": [{"name": "runner"}]}, spec)}}}

test_denies_token_by_default if {
	count(deny) > 0 with input as eval_job({})
}

test_denies_token_explicitly_mounted if {
	count(deny) > 0 with input as eval_job({"automountServiceAccountToken": true})
}

test_allows_no_token if {
	count(deny) == 0 with input as eval_job({"automountServiceAccountToken": false})
}

test_ignores_other_jobs if {
	count(deny) == 0 with input as {"kind": "Job", "metadata": {"name": "harness"}, "spec": {"template": {"spec": {"containers": [{"name": "harness"}]}}}}
}
