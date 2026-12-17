target "egress" {
  context = "containers/core/egress"
  tags = ["${REGISTRY}/core/egress:${TAG}"]
}
