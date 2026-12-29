#!/bin/bash
# Stub agent (/run.sh) for the hang suite's answered run: the reported hang's
# shape (#895). One model call through the edge, its answer printed, then the
# agent stays alive with no call in flight and a process of its own that left
# its process group, until something ends it.
python3 - <<'PY'
import json, os, urllib.request
req = urllib.request.Request(
    os.environ["ANTHROPIC_BASE_URL"].rstrip("/") + "/v1/messages",
    data=json.dumps({"model": os.environ.get("MODEL", "mock"), "max_tokens": 16,
                     "messages": [{"role": "user", "content": "Reply OK"}]}).encode(),
    headers={"content-type": "application/json", "anthropic-version": "2023-06-01",
             "x-api-key": os.environ.get("ANTHROPIC_API_KEY", "")})
print(urllib.request.urlopen(req, timeout=60).read().decode())
PY
echo DONE
setsid sleep 1000000 &
exec sleep 1000000
