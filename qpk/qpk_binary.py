# -*- coding: utf-8 -*-
"""Rust 核心可执行文件的子进程调用契约。

封装 encode / decode 两个子命令的固定参数顺序与输出捕获方式。调用方依据
返回码与 stdout / stderr 决定后续流程，本模块不解释进程输出内容。
"""
import subprocess

from .config import QPK_BIN


def encode(plain_daily, empty_root, core):
    """调用 encode 子命令，参数顺序为日线目录、侧目录、核心归档输出。"""
    return subprocess.run(
        [QPK_BIN, 'encode', plain_daily, empty_root, core],
        capture_output=True, text=True,
    )


def decode(rust_qpk, outdir):
    """调用 decode 子命令，参数顺序为 QPK1 归档、输出目录。"""
    return subprocess.run(
        [QPK_BIN, 'decode', rust_qpk, outdir],
        capture_output=True, text=True,
    )
