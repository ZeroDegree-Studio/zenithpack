# -*- coding: utf-8 -*-
"""容器防护回归测试：归档条目名越界与末尾校验和。"""
import os
import struct
import tempfile
import unittest
import zlib

from qpk.config import MAGIC
from qpk.container import _safe_out_path


class OutPathTests(unittest.TestCase):
    def test_nested_relative_name(self):
        p = _safe_out_path('/out', '股市/adjust/adj_sh600000.csv')
        self.assertTrue(p.endswith(os.path.join('股市', 'adjust', 'adj_sh600000.csv')))

    def test_rejects_unsafe_names(self):
        for bad in ('', '../evil.txt', 'a/../../evil.txt', '/abs.txt', 'C:/evil.txt',
                    'a//b.txt', 'a/./b.txt', 'a\\..\\evil.txt'):
            with self.assertRaises(ValueError, msg=bad):
                _safe_out_path('/out', bad)


class ChecksumTests(unittest.TestCase):
    def test_tampered_archive_fails_before_parsing(self):
        from qpk.container import decompress
        with tempfile.TemporaryDirectory() as td:
            path = os.path.join(td, 'bad.qpk')
            body = MAGIC + struct.pack('<II', 0, 0)
            crc = zlib.crc32(body) & 0xFFFFFFFF
            with open(path, 'wb') as f:
                f.write(body + struct.pack('<I', crc ^ 0xFFFFFFFF))
            with self.assertRaises(ValueError) as ctx:
                decompress(path, os.path.join(td, 'out'))
            self.assertIn('checksum', str(ctx.exception))


if __name__ == '__main__':
    unittest.main()
