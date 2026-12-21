target "benchmark-agentapprove" {
  context = "containers/benchmarks/agentapprove"
  contexts = {
    "${REGISTRY}/core/benchmark-base-duckdb" = "target:benchmark-base-duckdb"
    "${REGISTRY}/core/benchmark-base-slim" = "target:benchmark-base-slim"
  }
  tags = ["${REGISTRY}/benchmarks/agentapprove:${TAG}"]
}
