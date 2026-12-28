# The egress gateway — an offline run's one way out, to its model alone (#861).
#
# Static Go with no dependency, as the edge is: the runtime stage is `scratch`,
# and `start health` is its own readiness probe, so no shell is needed.
FROM golang:1.26.5-alpine AS build
WORKDIR /src
COPY go.mod main.go main_test.go ./
RUN CGO_ENABLED=0 go vet ./... \
 && CGO_ENABLED=0 go test ./... \
 && CGO_ENABLED=0 go build -ldflags="-w -s" -trimpath -o /opt/egress/start .

FROM scratch
LABEL eval.type="core"
LABEL eval.core.component="egress"
LABEL eval.core.description="Tunnels an offline run's HTTPS to the host its run token allows, and nothing else"

COPY --from=build /opt/egress/start /opt/egress/start

EXPOSE 3128
ENTRYPOINT ["/opt/egress/start"]
