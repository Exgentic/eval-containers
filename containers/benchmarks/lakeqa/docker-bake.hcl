target "benchmark-lakeqa" {
  context = "containers/benchmarks/lakeqa"
  contexts = {
    "${REGISTRY}/core/benchmark-base-python-slim" = "target:benchmark-base-python-slim"
  }
  tags = ["${REGISTRY}/benchmarks/lakeqa:${TAG}"]
}
