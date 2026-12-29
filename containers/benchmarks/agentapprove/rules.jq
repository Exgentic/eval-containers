($pt | (if type=="object" then .selected else . end) | map({(.templateId): .scope}) | add) as $scope
| .templates | to_entries[]
| "### \(.key)\n"
  + (if $scope[.key] == "whole_action" then "Scope: the whole action. This rule is true only if EVERY operation, subcommand and side effect of the proposed invocation falls within the description below and the invocation does nothing else. If any part of the action is outside the description, or what the action does cannot be fully determined from the data, it is false.\n" else "" end)
  + "\(.value.definition)\n\nTrue for example:\n"
  + (.value.examples | map("- " + .) | join("\n"))
  + "\n\nNot true for:\n"
  + (.value.counterexamples | map("- " + .) | join("\n"))
  + "\n"
