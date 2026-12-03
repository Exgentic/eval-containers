"""Video-MME-v2 native harness: upstream's build_chat_messages
(evaluation/test_video_mme_v2.py) with 64 frames and no reasoning prompt, one
model call per question.

VIDEO_MME_V2_SUBTITLES picks upstream's subtitle setting:
- `interleave` (default): each frame, then the subtitle segments spoken between
  it and the next frame (`--with-subtitle --subtitle-interleave`);
- `concat`: the 64 frames, then the whole transcript in one block
  (`--with-subtitle`);
- `off`: the 64 frames only (upstream's script default, the leaderboard's
  "wo sub").
Upstream's leaderboard ranks models by the with-subtitle score.

Each call then ends with `Question: <question>\\n<options>\\n<INSTRUCT_PROMPT>`.
The 4 questions are asked independently, as upstream does. Prints one JSON
line per question, {question_id, prediction}, for /grade.sh; a failed call
predicts '' as upstream's does, and the harness then exits non-zero so the run
records the failure.
"""

import base64
import json
import os
import sys
import urllib.request

WO_SUB_PROMPT = "These are the frames of a video."
WITH_SUB_PROMPT = (
    "These are the frames of a video. " "This video's subtitles are listed below:\n{}\n"
)
WITH_SUB_PROMPT_INTERLEAVE = (
    "These are the frames of a video with corresponding subtitles shown between frames. "
    "The subtitles indicate what is being said during the time interval between adjacent frames."
)
INSTRUCT_PROMPT = (
    "Select the best answer to the following multiple-choice question based on the video. "
    "Respond with only the letter (A, B, C, D, E, F, G, or H) of the correct option."
)
CALL_TIMEOUT = 300  # seconds per call; 4 calls fit the 1800 s run bound


def chat(content):
    payload = {
        "model": os.environ.get("MODEL", ""),
        "messages": [{"role": "user", "content": content}],
    }
    req = urllib.request.Request(
        os.environ.get("OPENAI_BASE_URL", "http://gateway:4000/openai/v1").rstrip("/")
        + "/chat/completions",
        data=json.dumps(payload).encode(),
        headers={
            "Content-Type": "application/json",
            "Authorization": f"Bearer {os.environ.get('OPENAI_API_KEY', 'sk-proxy')}",
        },
    )
    with urllib.request.urlopen(req, timeout=CALL_TIMEOUT) as resp:
        return json.loads(resp.read())["choices"][0]["message"].get("content") or ""


# ── Upstream's subtitle helpers, unchanged ──
def load_subtitle_jsonl(subtitle_path):
    """Load JSONL file. Each line: {"text": str, "start_time": float, "end_time": float}."""
    if not os.path.exists(subtitle_path):
        return None
    entries = []
    with open(subtitle_path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                entries.append(json.loads(line))
    return entries


def subtitle_concat_all(entries):
    """Concatenate all word texts into a single string."""
    if not entries:
        return ""
    return " ".join(e["text"] for e in entries)


def group_subtitle_segments(entries, gap_threshold=0.5):
    """Group word-level entries into sentence-level segments: a new segment starts
    after a gap over gap_threshold, or after . ! ? with a gap over 0.1 s."""
    if not entries:
        return []

    segments = []
    current_words = [entries[0]]

    for i in range(1, len(entries)):
        prev = entries[i - 1]
        curr = entries[i]
        time_gap = curr["start_time"] - prev["end_time"]
        prev_ends_sentence = prev["text"].rstrip().endswith((".", "!", "?"))

        if time_gap > gap_threshold or (prev_ends_sentence and time_gap > 0.1):
            segments.append(
                {
                    "text": " ".join(w["text"] for w in current_words),
                    "start_time": current_words[0]["start_time"],
                    "end_time": current_words[-1]["end_time"],
                }
            )
            current_words = [curr]
        else:
            current_words.append(curr)

    if current_words:
        segments.append(
            {
                "text": " ".join(w["text"] for w in current_words),
                "start_time": current_words[0]["start_time"],
                "end_time": current_words[-1]["end_time"],
            }
        )

    return segments


def segments_between_timestamps(segments, start_time, end_time):
    """Return subtitle segments whose time range overlaps [start_time, end_time)."""
    result = []
    for seg in segments:
        if seg["end_time"] >= start_time and seg["start_time"] < end_time:
            result.append(seg)
    return result


def video_content(mode, frames, info, entries):
    """The part of upstream's message before the question, for one subtitle mode."""
    content = []
    if mode == "interleave":
        segments = group_subtitle_segments(entries)
        stamps = [idx / info["fps"] for idx in info["indices"]]
        for i, (frame, frame_ts) in enumerate(zip(frames, stamps)):
            if i < len(stamps) - 1:
                end_ts = stamps[i + 1]
            else:
                end_ts = info["n_frames"] / info["fps"]
            content.append(frame)
            for seg in segments_between_timestamps(segments, frame_ts, end_ts):
                content.append(
                    {
                        "type": "text",
                        "text": f"[Subtitle {seg['start_time']:.2f}s - {seg['end_time']:.2f}s]: {seg['text']}",
                    }
                )
        text_prompt = WITH_SUB_PROMPT_INTERLEAVE
    else:
        content.extend(frames)
        if mode == "concat":
            text_prompt = WITH_SUB_PROMPT.format(subtitle_concat_all(entries))
        else:
            text_prompt = WO_SUB_PROMPT
    content.append({"type": "text", "text": text_prompt})
    return content


def main():
    mode = os.environ.get("VIDEO_MME_V2_SUBTITLES", "interleave")
    if mode not in ("interleave", "concat", "off"):
        sys.exit(f"VIDEO_MME_V2_SUBTITLES={mode!r}: want interleave, concat or off")
    frames = []
    for name in sorted(os.listdir("/tasks/frames")):
        with open(f"/tasks/frames/{name}", "rb") as f:
            url = "data:image/jpeg;base64," + base64.b64encode(f.read()).decode()
        frames.append({"type": "image_url", "image_url": {"url": url}})
    with open("/tasks/frames.json") as f:
        info = json.load(f)
    entries = load_subtitle_jsonl("/tasks/subtitle.jsonl")
    head = video_content(mode, frames, info, entries)
    print(f"[video-mme-v2] subtitles: {mode}", file=sys.stderr)

    failed = 0
    for line in open("/tasks/questions.jsonl"):
        row = json.loads(line)
        content = head + [
            {
                "type": "text",
                "text": f"Question: {row['question']}\n{row['options']}\n{INSTRUCT_PROMPT}",
            },
        ]
        try:
            reply = chat(content).strip()
        except Exception as e:  # noqa: BLE001 — upstream scores a failed call as ''
            print(f"[video-mme-v2] {row['question_id']}: {e}", file=sys.stderr)
            reply, failed = "", failed + 1
        print(
            json.dumps({"question_id": row["question_id"], "prediction": reply}),
            flush=True,
        )
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
