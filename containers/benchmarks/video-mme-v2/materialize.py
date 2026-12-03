"""Bake one Video-MME-v2 video as a task: its 4 questions and 64 frames.

    /tasks/id.txt             upstream video id (e.g. 001)
    /tasks/questions.jsonl    the video's 4 rows of test.parquet, upstream order
    /tasks/frames/NN.jpg      the 64 frames upstream's default config samples
    /tasks/frames.json        {fps, n_frames, indices}: each frame's timestamp is
                              index / fps, as upstream's build_chat_messages has it
    /tasks/subtitle.jsonl     the video's word-level subtitles (subtitle.zip),
                              {text, start_time, end_time} per line

The videos ship as 40 zips of 20 (videos/001.zip holds 001-020.mp4, 1-5 GB
each), so the one mp4 is read out of its zip with HTTP range requests instead
of downloading the archive. Frame indices are upstream's extract_frames()
(evaluation/test_video_mme_v2.py, nframe=64): step = n / 65, frames
int(i * step) for i in 1..64, n being the container's frame count (decord's
len(vid)).
"""

import io
import json
import os
import shutil
import subprocess
import sys
import time
import urllib.request
import zipfile

import pyarrow.parquet as pq

rev, video_id, out = sys.argv[1], sys.argv[2], sys.argv[3]
BASE = f"https://huggingface.co/datasets/MME-Benchmarks/Video-MME-v2/resolve/{rev}"
NFRAME = 64


def fetch(req):
    """urlopen + read with a timeout and retries: a stalled read otherwise hangs
    the build forever (seen in an OpenShift build pod)."""
    for attempt in range(5):
        try:
            with urllib.request.urlopen(req, timeout=60) as r:
                return r, r.read()
        except OSError as e:
            print(
                f"fetch {req.full_url} failed ({e}); retry {attempt + 1}/5",
                file=sys.stderr,
            )
            time.sleep(5 * (attempt + 1))
    raise RuntimeError(f"could not fetch {req.full_url}")


class HttpFile(io.RawIOBase):
    """A seekable read-only file over HTTP range requests."""

    def __init__(self, url):
        # Keep the HF url, not the CDN redirect it resolves to: the redirect is a
        # signed URL that expires, and each range read re-resolves it.
        # The size comes from a one-byte range read, not a HEAD: the image's
        # Python 3.12 urllib follows a HEAD's redirect with a GET, which pulls the
        # whole archive (3.4 GB for videos/003.zip) into memory.
        r, _ = fetch(urllib.request.Request(url, headers={"Range": "bytes=0-0"}))
        self.url, self.size = url, int(r.headers["Content-Range"].rpartition("/")[2])
        self.pos = 0

    def readable(self):
        return True

    def seekable(self):
        return True

    def tell(self):
        return self.pos

    def seek(self, off, whence=0):
        self.pos = {0: off, 1: self.pos + off, 2: self.size + off}[whence]
        return self.pos

    def readinto(self, b):
        n = min(len(b), self.size - self.pos)
        if n <= 0:
            return 0
        rng = {"Range": f"bytes={self.pos}-{self.pos + n - 1}"}
        _, data = fetch(urllib.request.Request(self.url, headers=rng))
        b[: len(data)] = data
        self.pos += len(data)
        return len(data)


with open("/tmp/test.parquet", "wb") as f:
    f.write(fetch(urllib.request.Request(f"{BASE}/test.parquet"))[1])
rows = [
    r
    for r in pq.read_table("/tmp/test.parquet").to_pylist()
    if r["video_id"] == video_id
]
assert len(rows) == 4, f"video {video_id!r}: expected 4 questions, got {len(rows)}"

os.makedirs(f"{out}/frames", exist_ok=True)
with open(f"{out}/id.txt", "w") as f:
    f.write(video_id)
with open(f"{out}/questions.jsonl", "w") as f:
    f.writelines(json.dumps(r) + "\n" for r in rows)

archive = f"{BASE}/videos/{(int(video_id) - 1) // 20 + 1:03d}.zip"
with zipfile.ZipFile(io.BufferedReader(HttpFile(archive), 8 << 20)) as z:
    with z.open(f"{video_id}.mp4") as src, open("/tmp/video.mp4", "wb") as dst:
        shutil.copyfileobj(src, dst, 8 << 20)

probe = json.loads(
    subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=nb_frames,avg_frame_rate",
            "-of",
            "json",
            "/tmp/video.mp4",
        ],
        text=True,
    )
)["streams"][0]
n = int(probe["nb_frames"])
# decord's get_avg_fps() is the stream's avg_frame_rate, which upstream divides
# each frame index by for that frame's timestamp.
num, _, den = probe["avg_frame_rate"].partition("/")
fps = float(num) / float(den or 1)
step = n / (NFRAME + 1)
indices = [int(i * step) for i in range(1, NFRAME + 1)]
with open(f"{out}/frames.json", "w") as f:
    json.dump({"fps": fps, "n_frames": n, "indices": indices}, f)
select = "+".join(f"eq(n\\,{i})" for i in indices)
subprocess.run(
    [
        "ffmpeg",
        "-nostdin",
        "-v",
        "error",
        "-i",
        "/tmp/video.mp4",
        "-an",
        "-vf",
        f"select={select}",
        "-fps_mode",
        "passthrough",
        "-q:v",
        "2",
        f"{out}/frames/%02d.jpg",
    ],
    check=True,
)
got = len(os.listdir(f"{out}/frames"))
assert got == NFRAME, f"video {video_id}: extracted {got} of {NFRAME} frames"

# Subtitles: one 8 MB zip of 800 word-level JSONL files. Upstream's with-subtitle
# setting is the one its leaderboard ranks by.
with zipfile.ZipFile(io.BufferedReader(HttpFile(f"{BASE}/subtitle.zip"), 1 << 20)) as z:
    name = f"subtitle/{video_id}.jsonl"
    sub = z.read(name) if name in z.namelist() else b""
with open(f"{out}/subtitle.jsonl", "wb") as f:
    f.write(sub)
words = sum(1 for line in sub.splitlines() if line.strip())
print(
    f"video {video_id}: {n} frames at {fps:.3f} fps, sampled {NFRAME}; {words} subtitle words"
)
