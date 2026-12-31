#!/usr/bin/env python3
"""Measure the official PaddleOCR 3.8 ONNX pipeline on a fixed image set."""

import argparse
import importlib.metadata
import json
import math
import platform
import time
from pathlib import Path


def percentile(values, fraction):
    ordered = sorted(values)
    rank = max(1, math.ceil(len(ordered) * fraction))
    return ordered[rank - 1]


def latency_stats(latencies):
    return {
        "samples": latencies,
        "p50": percentile(latencies, 0.5),
        "p95": percentile(latencies, 0.95),
        "max": max(latencies),
    }


def read_image(path):
    import numpy as np
    from PIL import Image, ImageOps

    with Image.open(path) as source:
        image = ImageOps.exif_transpose(source)
        if "A" in image.getbands() or "transparency" in image.info:
            rgba = image.convert("RGBA")
            image = Image.new("RGB", rgba.size, "white")
            image.paste(rgba, mask=rgba.getchannel("A"))
        # PaddleOCR expects a contiguous BGR array.
        return np.asarray(image.convert("RGB"))[:, :, ::-1].copy()


def cpu_name():
    try:
        cpu_info = Path("/proc/cpuinfo").read_text(errors="ignore")
    except OSError:
        cpu_info = ""
    for line in cpu_info.splitlines():
        if line.startswith(("model name", "Model name")):
            return line.split(":", 1)[1].strip()
    return platform.processor() or platform.machine()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("images", nargs="+", type=Path)
    parser.add_argument("--size", choices=("tiny", "small", "medium"), default="small")
    parser.add_argument("--warmup", type=int, default=2)
    parser.add_argument("--runs", type=int, default=7)
    args = parser.parse_args()
    if args.warmup < 0 or args.runs < 1:
        parser.error("--warmup must be >= 0 and --runs must be >= 1")
    for path in args.images:
        if not path.is_file():
            parser.error(f"image does not exist: {path}")

    import onnxruntime
    import psutil
    from paddleocr import PaddleOCR

    started = time.perf_counter()
    ocr = PaddleOCR(
        text_detection_model_name=f"PP-OCRv6_{args.size}_det",
        text_recognition_model_name=f"PP-OCRv6_{args.size}_rec",
        engine="onnxruntime",
        device="cpu",
        engine_config={"intra_op_num_threads": 2},
        use_doc_orientation_classify=False,
        use_doc_unwarping=False,
        use_textline_orientation=False,
    )
    init_ms = (time.perf_counter() - started) * 1000
    report = {
        "paddleocr": importlib.metadata.version("paddleocr"),
        "onnxruntime": onnxruntime.__version__,
        "model": f"PP-OCRv6_{args.size}",
        "engine": "onnxruntime-cpu",
        "intra_threads": 2,
        "percentile_method": "nearest-rank",
        "timing_scope": "predecoded-image-to-ocr-result",
        "cpu": cpu_name(),
        "logical_cpus": psutil.cpu_count(),
        "pipeline_init_ms": init_ms,
        "warmup_runs": args.warmup,
        "measured_runs_per_image": args.runs,
        "inputs": [],
    }
    for path in args.images:
        try:
            image = read_image(path)
        except (OSError, ValueError) as error:
            parser.error(f"cannot decode image: {path}: {error}")
        started = time.perf_counter()
        ocr.predict(image)
        first_ms = (time.perf_counter() - started) * 1000
        for _ in range(args.warmup):
            ocr.predict(image)
        latencies = []
        result = None
        for _ in range(args.runs):
            started = time.perf_counter()
            result = ocr.predict(image)
            latencies.append((time.perf_counter() - started) * 1000)
        if not result:
            text_blocks = []
        else:
            text_blocks = result[0].get("rec_texts", [])
        report["inputs"].append(
            {
                "path": str(path),
                "width": image.shape[1],
                "height": image.shape[0],
                "first_ms": first_ms,
                "latency_ms": latency_stats(latencies),
                "block_count": len(text_blocks),
                "text": "\n".join(text_blocks),
            }
        )
    report["rss_mb"] = psutil.Process().memory_info().rss / (1024 * 1024)
    print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
