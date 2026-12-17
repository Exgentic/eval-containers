# Unit tests for the Job-name policy. Run with
# `conftest verify --policy tests/static/policy/helm`.
package main

import rego.v1

indexed(name, completions) := {"kind": "Job", "metadata": {"name": name}, "spec": {"completionMode": "Indexed", "completions": completions}}

# 60 characters: `-250` makes its last pod's hostname 64 (#904).
test_denies_an_indexed_job_with_no_room_for_its_last_index if {
	count(deny) > 0 with input as indexed("osworld-verified-offline-mini-swe-agent-20261216-215908-ef77", 251)
}

test_allows_an_indexed_job_whose_last_index_fits if {
	count(deny) == 0 with input as indexed("osworld-verified-offline-mini-swe-agent-20261216-2-415a72be", 251)
}

# The same 60 characters are a legal name for a Job that is not Indexed.
test_allows_the_same_name_on_a_job_that_is_not_indexed if {
	count(deny) == 0 with input as {"kind": "Job", "metadata": {"name": "osworld-verified-offline-mini-swe-agent-20261216-215908-ef77"}, "spec": {}}
}

# A dot is legal in a Job name but not in a DNS label, so a pod hostname cannot
# carry one, whatever its length.
test_denies_an_indexed_job_whose_last_pod_hostname_has_a_dot if {
	count(deny) > 0 with input as indexed("aime-codex-v1.2", 90)
}
