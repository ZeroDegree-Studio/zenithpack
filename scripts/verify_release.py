#!/usr/bin/env python3
"""发布存档校验的薄封装。

先用 ``python -m qpk decompress`` 将存档解包到临时目录，再用
``python -m qpk verify`` 对源目录与解包目录做内容级 SHA-256 比对。
全部一致返回 0，存在差异或参数错误返回 1。

用法（相对路径，在仓库根目录执行）：
    python scripts/verify_release.py \\
        --archive <存档.qpk> --source <源目录>
"""
import argparse
import os
import subprocess
import sys
import tempfile

# 仓库根目录为脚本所在 scripts/ 的上级目录
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def run(module_args):
    """在仓库根目录调用 qpk 模块，返回子进程退出码。"""
    return subprocess.run(
        [sys.executable, "-m", "qpk"] + module_args,
        cwd=ROOT,
    ).returncode


def main(argv=None):
    parser = argparse.ArgumentParser(description="校验 QPK2 发布存档的内容一致性")
    parser.add_argument("--archive", required=True, help="待校验存档路径（相对仓库根目录）")
    parser.add_argument("--source", required=True, help="原始源目录路径（相对仓库根目录）")
    parser.add_argument(
        "--keep-workdir",
        action="store_true",
        help="保留解包临时目录以便排查；默认校验后清理",
    )
    args = parser.parse_args(argv)

    archive = os.path.join(ROOT, args.archive)
    source = os.path.join(ROOT, args.source)
    if not os.path.isfile(archive):
        parser.error("存档不存在：{}".format(args.archive))
    if not os.path.isdir(source):
        parser.error("源目录不存在：{}".format(args.source))

    workdir = tempfile.mkdtemp(prefix="qpk-verify-", dir=ROOT)
    print("[verify_release] 解包目标：{}".format(os.path.relpath(workdir, ROOT)))
    try:
        rc = run(["decompress", archive, workdir])
        if rc != 0:
            print("[verify_release] 解包失败，退出码 {}".format(rc))
            return 1
        rc = run(["verify", source, workdir])
        if rc != 0:
            print("[verify_release] 内容校验未通过，退出码 {}".format(rc))
            return 1
        print("[verify_release] 校验通过：内容 SHA-256 全部一致")
        return 0
    finally:
        if not args.keep_workdir:
            import shutil
            shutil.rmtree(workdir, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
