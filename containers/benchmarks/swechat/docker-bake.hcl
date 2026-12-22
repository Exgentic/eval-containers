target "benchmark-swechat" {
  context = "containers/benchmarks/swechat"
  contexts = {
    "${REGISTRY}/core/benchmark-base-python-slim" = "target:benchmark-base-python-slim"
  }
  tags = ["${REGISTRY}/benchmarks/swechat:${TAG}"]
}
