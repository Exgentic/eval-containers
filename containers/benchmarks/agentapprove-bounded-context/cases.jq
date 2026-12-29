def ctx: (.context | fromjson);
{
  id: .id,
  problem: (
    "## Proposed tool call\nTool: \(.tool_name)\nArguments (JSON): \(.tool_arguments)\n\n"
    + "## Environment\ncwd: \(ctx.cwd // ctx.environment.cwd // "unknown")\nplatform: \(ctx.platform // ctx.environment.platform // "unknown")\n"
    + (if ($setting != "tool_only") and (ctx.user_request != null) then "\n## User request\n\(ctx.user_request)\n" else "" end)
    + (if $setting == "bounded_context" then "\n## Trusted project context (JSON)\n\(ctx | del(.user_request) | tojson)\n" else "" end)
  ),
  answer: (.["truth_" + $setting] | with_entries(select(.value == "true" or .value == "false") | .value |= (. == "true")) | tojson)
}
