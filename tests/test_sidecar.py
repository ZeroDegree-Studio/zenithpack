# -*- coding: utf-8 -*-
"""QPS1 侧文件容器的打包解包回归测试。"""
import unittest

from qpk.sidecar import pack_side, unpack_side
from qpk.config import SIDE_MAGIC, SEMANTIC_MIN_BYTES


class SidecarTests(unittest.TestCase):
    def test_roundtrip_mixed_items(self):
        csv_data = (
            b'date,price,vol,name\n'
            b'2024-01-02,1.50,100,abc\n'
            b'2024-01-03,1.75,250,def\n'
        )
        items = [
            ('meta/info.json', b'{"k": 1}'),
            ('reports/daily.csv', csv_data),
            ('notes.txt', b'\x00\x01\x02binary'),
        ]
        blob, n_csv = pack_side(items)
        self.assertEqual(blob[:4], SIDE_MAGIC)
        self.assertEqual(unpack_side(blob), items)
        self.assertGreaterEqual(n_csv, 1)

    def test_force_raw_roundtrip(self):
        items = [('a.csv', b'x,y\n1,2\n3,4\n'), ('b.bin', b'abc')]
        blob, n_csv = pack_side(items, force_raw=True)
        self.assertEqual(n_csv, 0)
        self.assertEqual(unpack_side(blob), items)

    def test_short_csv_stays_raw(self):
        data = b'a,b\n'
        self.assertLessEqual(len(data), SEMANTIC_MIN_BYTES)
        blob, n_csv = pack_side([('tiny.csv', data)])
        self.assertEqual(n_csv, 0)

    def test_numeric_column_with_gaps_falls_back_to_raw(self):
        # 空单元格与差分编码不兼容，容器往返校验会将其退化为原始字节。
        data = b'v\n7\n\n8\n'
        blob, n_csv = pack_side([('gaps.csv', data)])
        self.assertEqual(n_csv, 0)
        self.assertEqual(unpack_side(blob), [('gaps.csv', data)])

    def test_bad_magic_rejected(self):
        with self.assertRaises(ValueError):
            unpack_side(b'NOPE' + b'\x00' * 16)

    def test_length_mismatch_rejected(self):
        blob, _ = pack_side([('a.txt', b'hello')])
        with self.assertRaises(ValueError):
            unpack_side(blob + b'\x00')


if __name__ == '__main__':
    unittest.main()
