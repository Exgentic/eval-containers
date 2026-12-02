"""LakeQA grader: upstream's exact match (evaluation/metrics.py) on /home/agent/answer.txt.

normalize_text is copied verbatim from upstream so scoring matches its
`correct` field (exact_match == 1.0). Fail-closed: a missing or empty answer
scores 0.
"""

import os
import re

ANSWER = "/home/agent/answer.txt"


def normalize_text(text: str) -> str:
    """Normalize text for comparison (verbatim from upstream metrics.py)."""
    if not isinstance(text, str):
        text = str(text)
    text = text.lower()
    text = re.sub(r"[^\w\s]", " ", text)
    text = " ".join(text.split())
    return text


def main():
    os.makedirs("/logs/verifier", exist_ok=True)
    gold = os.environ.get("EXPECTED_ANSWER", "")
    pred = ""
    if os.path.exists(ANSWER):
        with open(ANSWER, encoding="utf-8", errors="replace") as f:
            pred = f.read()
    else:
        print(f"grade: no {ANSWER} - agent produced no answer; scoring 0")
    ok = bool(normalize_text(pred)) and normalize_text(pred) == normalize_text(gold)
    reward = 1.0 if ok else 0.0
    with open("/logs/verifier/reward.txt", "w") as f:
        f.write(repr(reward))
    print(f"[score] gold={gold!r} pred={pred.strip()[:80]!r} reward={reward}")


if __name__ == "__main__":
    main()
