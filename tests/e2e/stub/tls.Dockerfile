# A model upstream that answers over HTTPS, for the egress gateway (#861).
#
# Go's transport sends a call through HTTPS_PROXY as a CONNECT for an https URL
# only, so the gateway stub, plain HTTP, cannot stand in for a provider here.
# openssl's s_server serves /www's files, the gateway stub's model list with
# its `usage` among them. Its certificate is made here, for the name of the
# Service it runs behind (stub-tls), and the test hands the same file to the
# edge as its trust store.
FROM alpine:3.22
RUN apk add --no-cache openssl \
 && openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
      -subj /CN=stub-tls -addext subjectAltName=DNS:stub-tls -days 3650 \
      -keyout /key.pem -out /cert.pem 2>/dev/null \
 && mkdir -p /www/v1 \
 && printf '{"object":"list","data":[{"id":"stub","object":"model"}],"usage":{"prompt_tokens":11,"completion_tokens":3,"total_tokens":14}}\n' > /www/v1/models
WORKDIR /www
CMD ["openssl", "s_server", "-quiet", "-accept", "443", "-cert", "/cert.pem", "-key", "/key.pem", "-WWW"]
