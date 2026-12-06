#!/usr/bin/env python3
"""假引擎：模拟推理引擎的日志与吞吐输出，用于端到端验证 InferHub 全链路。

用法（在 InferHub 的引擎配置里把它设为可执行文件，解释器填 python）：
    python mock-engine.py --model /path/to/model.gguf --port 8080

它不做任何推理，只按固定节拍打印日志，方便验证：
- 日志实时渲染、过滤、级别高亮；
- tok/s 与 TTFT 是否被解析成吞吐曲线；
- 停止按钮能否在超时窗口内结束进程。
"""

import argparse
import math
import signal
import sys
import time

running = True


def _stop(signum, _frame):
    global running
    running = False
    print(f"[mock] received signal {signum}, shutting down gracefully", flush=True)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", default="mock.gguf")
    parser.add_argument("--port", type=int, default=8080)
    parser.add_argument("--ctx-size", type=int, default=4096)
    args, _unknown = parser.parse_known_args()

    signal.signal(signal.SIGINT, _stop)
    if hasattr(signal, "SIGTERM"):
        signal.signal(signal.SIGTERM, _stop)

    print(f"[mock] loading model {args.model}", flush=True)
    print(f"[mock] ctx_size = {args.ctx_size}, listening on 127.0.0.1:{args.port}", flush=True)
    print("[mock] server is ready, waiting for requests", flush=True)

    tick = 0
    try:
        while running:
            tick += 1
            # 吞吐围绕 40 上下波动，便于肉眼判断曲线是否跟随
            tps = 40 + 12 * math.sin(tick / 4.0)
            ttft = 120 + 30 * math.cos(tick / 3.0)
            print(f"[mock] slot release: id 0 | task {tick} | {tps:.1f} tok/s", flush=True)
            if tick % 5 == 0:
                print(f"[mock] TTFT: {ttft:.0f} ms", flush=True)
            if tick % 11 == 0:
                print("[mock] warning: kv cache usage above 80%", flush=True)
            time.sleep(1.0)
    except KeyboardInterrupt:
        print("[mock] interrupted", flush=True)

    print("[mock] bye", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
