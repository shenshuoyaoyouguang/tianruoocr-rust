#!/usr/bin/env python3
"""Measure the official PaddleOCR 3.8 ONNX pipeline on a fixed image set."""

import argparse
import importlib.metadata
import math
import json
import platform
import statistics
import time
from pathlib import Path

import onnxruntime
import psutil
from paddleocr import PaddleOCR


def percentile(values, fraction):
    ordered = sorted(values)
    rank = max(1, math.ceil(len(ordered) * fraction))
    return ordered[rank - 1]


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

    started = time.perf_counter()
    ocr = PaddleOCR(
        text_detection_model_name=f"PP-OCRv6_{args.size}_det",
        text_recognition_model_name=f"PP-OCRv6_{args.size}_rec",
        engine="onnxruntime",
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
        "cpu": cpu_name(),
        "logical_cpus": psutil.cpu_count(),
        "pipeline_init_ms": init_ms,
        "warmup_runs": args.warmup,
        "measured_runs_per_image": args.runs,
        "inputs": [],
    }
    for path in args.images:
        for _ in range(args.warmup):
            ocr.predict(str(path))
        latencies = []
        result = None
        for _ in range(args.runs):
            started = time.perf_counter()
            result = ocr.predict(str(path))
            latencies.append((time.perf_counter() - started) * 1000)
        if not result:
            text_blocks = []
        else:
            text_blocks = result[0].get("rec_texts", [])
        report["inputs"].append(
            {
                "path": str(path),
                "latency_ms": {
                    "samples": latencies,
                    "p50": statistics.median(latencies),
                    "p95": percentile(latencies, 0.95),
                    "max": max(latencies),
                },
                "block_count": len(text_blocks),
                "text": "\n".join(text_blocks),
            }
        )
    report["rss_mb"] = psutil.Process().memory_info().rss / (1024 * 1024)
    print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
