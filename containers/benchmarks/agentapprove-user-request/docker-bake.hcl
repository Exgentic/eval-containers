target "benchmark-agentapprove-user-request" {
  context = "containers/benchmarks/agentapprove-user-request"
  contexts = {
    "${REGISTRY}/core/benchmark-base-duckdb" = "target:benchmark-base-duckdb"
    "${REGISTRY}/core/benchmark-base-slim" = "target:benchmark-base-slim"
  }
  tags = ["${REGISTRY}/benchmarks/agentapprove-user-request:${TAG}"]
}
