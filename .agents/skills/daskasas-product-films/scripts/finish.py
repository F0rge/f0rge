"""Finish a 174-frame shot sequence, or audit a standard-cut delivery."""

from __future__ import annotations

import argparse
import json
import struct
import subprocess as sp
from pathlib import Path
from tempfile import TemporaryDirectory

from film_timeline import BLACK, COUNT, FPS, PROOFS, STARTS

CUTS = (*STARTS, BLACK)
FF = ["ffmpeg", "-v", "error", "-xerror", "-nostdin"]


def fail_if(condition, message):
    if condition:
        raise ValueError(message)


def check_motion(frames):
    fail_if(
        len(frames) != COUNT or any(sum(f) > 3600 * 8 for f in frames[BLACK:]),
        "Check frame count or dark tail",
    )
    for start, stop in zip(CUTS, CUTS[1:]):
        # Check disjoint intervals so one jump to a still cannot pass.
        # Sample at 12 Hz to see slow arcs even after scaling to 80 px.
        # Exclude the final exposure fade.
        shot = frames[start : min(stop, 164) : 2]
        changes = (
            sum(abs(x - y) for x, y in zip(a, b)) / 3600 for a, b in zip(shot, shot[1:])
        )
        fail_if(sum(delta > 0.5 for delta in changes) < 3, f"Static shot at {start}")


def inspect(movie):
    meta = json.loads(
        sp.check_output(
            ["ffprobe", "-v", "error", "-show_streams", "-of", "json", movie]
        )
    )
    streams = {stream["codec_type"]: stream for stream in meta["streams"]}
    fail_if(
        len(meta["streams"]) != 2 or set(streams) != {"video", "audio"},
        "Expected one video and one audio track",
    )
    video, audio = streams["video"], streams["audio"]
    fail_if(
        (
            video["codec_name"],
            video["width"],
            video["height"],
            video["pix_fmt"],
            video["avg_frame_rate"],
            video["nb_frames"],
        )
        != ("h264", 2560, 1440, "yuv420p", "24/1", "174"),
        "Expected 174 frames of 1440p H.264 at 24 fps",
    )
    fail_if(
        any(
            video.get(k) != "bt709"
            for k in ("color_space", "color_primaries", "color_transfer")
        ),
        "Missing BT.709 tags",
    )
    fail_if(
        (audio["codec_name"], audio["channels"]) != ("aac", 2), "Expected stereo AAC"
    )
    fail_if(
        any(abs(float(s["duration"]) - COUNT / FPS) > 0.025 for s in (video, audio)),
        "Check soundtrack and picture duration",
    )
    with movie.open("rb") as stream:
        while True:
            header = stream.read(8)
            fail_if(len(header) != 8, "Missing fast-start MP4 metadata")
            length, kind = struct.unpack(">I4s", header)
            if kind == b"moov":
                break
            fail_if(kind == b"mdat" or length < 8, "Expected fast-start MP4")
            stream.seek(length - 8, 1)
    sound = sp.check_output(
        FF + ["-i", movie, "-map", "0:a:0", "-ar", "8000", "-f", "s16le", "-"]
    )
    # Ignore tiny values introduced by AAC on a nominally silent track.
    peak = max((abs(n) for (n,) in struct.iter_unpack("<h", sound)), default=0)
    fail_if(peak < 64, "Silent soundtrack")
    grey = sp.check_output(
        FF + ["-i", movie, "-vf", "scale=80:45,format=gray", "-f", "rawvideo", "-"]
    )
    frames = [grey[i : i + 3600] for i in range(0, len(grey), 3600)]
    check_motion(frames)
    print(
        f"{movie} verified 2560x1440 · 174 frames · 7.25s · stereo · {movie.stat().st_size / 1e6:.1f} MB"
    )


def finish(folder, audio, out, stills):
    fail_if(not audio.is_file(), "Supply a stereo score")
    fail_if(out.exists(), "Use a fresh output directory")
    for frame in range(COUNT):
        name = folder / f"{frame:03}.png"
        with name.open("rb") as stream:
            header = stream.read(26)
        fail_if(
            header[:8] != b"\x89PNG\r\n\x1a\n"
            or header[16:26] != struct.pack(">IIBB", 2560, 1440, 16, 2),
            f"{name} must be 2560x1440 RGB16 PNG",
        )
    fail_if(
        any(not first <= i < end for i, first, end in zip(stills, CUTS, CUTS[1:])),
        "Select one still per shot in order",
    )
    out.mkdir(parents=True, exist_ok=False)
    movie = out / "film.mp4"
    keyframes = "expr:" + "+".join(f"eq(n,{n})" for n in CUTS[1:-1])
    filters = "scale=flags=spline+accurate_rnd+full_chroma_int:in_range=pc:out_range=tv:out_color_matrix=bt709,format=yuv420p,unsharp=5:5:0.21:3:3:0"
    tags = "h264_metadata=colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1:video_full_range_flag=0"
    with TemporaryDirectory() as work:
        grade = Path(work) / "grade"
        sp.run(
            [
                "c++",
                "-std=c++17",
                "-O3",
                Path(__file__).with_name("grade.cpp"),
                "-o",
                grade,
            ],
            check=True,
        )
        decode = FF + [
            "-threads",
            "4",
            "-framerate",
            "24",
            "-start_number",
            "0",
            "-i",
            folder / "%03d.png",
            "-frames:v",
            "174",
            "-pix_fmt",
            "rgb48le",
            "-f",
            "rawvideo",
            "-",
        ]
        encode = FF + [
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgb48le",
            "-video_size",
            "2560x1440",
            "-framerate",
            "24",
            "-i",
            "-",
            "-i",
            audio,
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-vf",
            filters,
            "-c:v",
            "libx264",
            "-preset",
            "slow",
            "-threads",
            "6",
            "-crf",
            "14",
            "-profile:v",
            "high",
            "-g",
            "48",
            "-x264-params",
            "aq-mode=3:aq-strength=0.85:deblock=-1,-1",
            "-force_key_frames",
            keyframes,
            "-c:a",
            "aac",
            "-b:a",
            "256k",
            "-ar",
            "48000",
            "-t",
            "7.25",
            Path(work) / "encoded.mp4",
        ]
        with sp.Popen(decode, stdout=sp.PIPE) as src:
            with sp.Popen([grade], stdin=src.stdout, stdout=sp.PIPE) as effect:
                src.stdout.close()
                with sp.Popen(encode, stdin=effect.stdout) as dest:
                    effect.stdout.close()
                    for proc in (dest, effect, src):
                        fail_if(proc.wait() != 0, f"Failed at {proc.args[0]}")
        # Some FFmpeg versions drop colour tags when converting RGB48
        # and encoding H.264 in one pass. Tag the completed bitstream and
        # MP4 container together without a second lossy encode.
        sp.run(
            FF
            + [
                "-i",
                Path(work) / "encoded.mp4",
                "-c",
                "copy",
                "-bsf:v",
                tags,
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
                "-movflags",
                "+faststart+write_colr",
                movie,
            ],
            check=True,
        )
    inspect(movie)

    def grab(indices, scale, path, extra):
        choose = "+".join(f"eq(n,{i})" for i in indices)
        vf = f"select='{choose}',setpts=N/24/TB,scale={scale}:flags=lanczos:in_color_matrix=bt709:out_color_matrix=bt601:out_range=pc"
        sp.run(
            FF
            + [
                "-i",
                movie,
                "-vf",
                vf + extra,
                "-q:v",
                "1",
                "-fps_mode",
                "passthrough",
                "-start_number",
                "0",
                out / path,
            ],
            check=True,
        )

    grab(stills, "1536:864", "still-%d.jpg", ",format=yuvj444p")
    review = [i for a, b in zip(CUTS, CUTS[1:]) for i in (a, (a + b) // 2, b - 1)]
    grab(review, "352:198", "review.jpg", ",tile=3x8:padding=2")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", type=Path)
    parser.add_argument("--stills", type=int, nargs=8, default=PROOFS)
    parser.add_argument("paths", type=Path, nargs="*", metavar="PATH")
    args = parser.parse_args()
    if args.check and not args.paths:
        inspect(args.check)
    elif not args.check and len(args.paths) == 3:
        finish(*args.paths, args.stills)
    else:
        parser.error("Use FRAMES AUDIO NEW_OUTPUT_DIR or --check FILM")
