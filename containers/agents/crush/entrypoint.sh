#!/bin/bash
set -euo pipefail
export XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
mkdir -p "$XDG_CONFIG_HOME/crush"
DM="${MODEL:-default}"
DB="${OPENAI_BASE_URL:-http://model:4000/v1}"
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
# EVAL_MODEL_CONTEXT_WINDOW (agents rules 25-26) is crush's context_window (128000
# unless told), and crush keeps its own summarizing: when 20% of the window is
# left (20k above 200k). Its reply cap, 8192, is already min(its cap, window/4)
# for any window it can fit; 80% plus 8192 fits from 40960 up, and a smaller
# window fails before the first call.
CW="${EVAL_MODEL_CONTEXT_WINDOW:-128000}"
if [ "$CW" -lt 40960 ]; then
  echo "crush: EVAL_MODEL_CONTEXT_WINDOW=$CW is too small to hold a reply and a compacted prompt" >&2
  exit 2
fi
# EVAL_MODEL_IMAGE_INPUT is the model's supports_attachments, crush's own setting
# for it (false unless told): told true, crush's view tool hands the model the
# images it opens; told false, it answers "This model (<id>) does not support
# image data." Unset, the key is left out.
ATT=""
case "${EVAL_MODEL_IMAGE_INPUT:-}" in
  true|false) ATT=",\"supports_attachments\":$EVAL_MODEL_IMAGE_INPUT" ;;
esac
cat > "$XDG_CONFIG_HOME/crush/crush.json" <<CONF
{
  "\$schema": "https://charm.land/crush.json",
  "providers": {
    "eval-containers": {
      "type": "openai-compat",
      "base_url": "${DB}",
      "api_key": "\$OPENAI_API_KEY",
      "models": [{"id":"${DM}","name":"${DM}","context_window":${CW},"default_max_tokens":8192${ATT}}]
    }
  },
  "permissions": {
    "allowed_tools": ["bash","edit","multiedit","write","view","ls","glob","grep","fetch","download","web_fetch","web_search","todos","sourcegraph","lsp_diagnostics","lsp_references","lsp_restart","job_output","job_kill","list_mcp_resources","read_mcp_resource"]
  },
  "options": {"disable_metrics":true,"disable_provider_auto_update":true,"disable_default_providers":true,"disable_notifications":true}
}
CONF
# The task is crush's stdin, which crush ends with a blank line: as an argument,
# one over 128 KiB fails exec, and one beginning with "-" is parsed as options.
exec crush run -q -m "eval-containers/${DM}" < "$EVAL_TASK_FILE"
