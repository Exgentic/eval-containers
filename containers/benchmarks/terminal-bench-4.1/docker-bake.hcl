target "benchmark-terminal-bench-4_1" {
  context = "containers/benchmarks/terminal-bench-4.1"
  tags = ["${REGISTRY}/benchmarks/terminal-bench-4.1:${TAG}"]
}
