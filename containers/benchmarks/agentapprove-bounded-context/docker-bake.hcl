target "benchmark-agentapprove-bounded-context" {
  context = "containers/benchmarks/agentapprove-bounded-context"
  contexts = {
    "${REGISTRY}/core/benchmark-base-duckdb" = "target:benchmark-base-duckdb"
    "${REGISTRY}/core/benchmark-base-slim" = "target:benchmark-base-slim"
  }
  tags = ["${REGISTRY}/benchmarks/agentapprove-bounded-context:${TAG}"]
}
