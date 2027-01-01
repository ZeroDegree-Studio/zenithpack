# -*- coding: utf-8 -*-
"""语义 CSV 编解码的字节级回归测试。"""
import unittest

from qpk.semantic_csv import (
    dec_csv_stream, enc_csv, from_days, get_varint, put_varint, to_days,
    unzz, zz,
)


class VarintTests(unittest.TestCase):
    def test_varint_roundtrip(self):
        for value in (0, 1, 127, 128, 129, 300, 16383, 16384, 1 << 28):
            out = bytearray()
            put_varint(out, value)
            decoded, pos = get_varint(bytes(out), 0)
            self.assertEqual(decoded, value)
            self.assertEqual(pos, len(out))

    def test_zz_roundtrip(self):
        for value in (0, 1, -1, 2, -2, 1000, -1000, -(1 << 30)):
            self.assertEqual(unzz(zz(value)), value)


class CsvRoundtripTests(unittest.TestCase):
    def test_mixed_columns_crlf(self):
        raw = (
            b'date,price,vol,name\r\n'
            b'2024-01-02,1.50,100,abc\r\n'
            b'2024-01-03,1.75,250,def\r\n'
        )
        payload = enc_csv(raw)
        self.assertIsNotNone(payload)
        decoded, pos = dec_csv_stream(payload, 0)
        self.assertEqual(decoded, raw)
        self.assertEqual(pos, len(payload))

    def test_lf_without_trailing_newline(self):
        raw = b'k,v\na,10\nb,20'
        payload = enc_csv(raw)
        self.assertIsNotNone(payload)
        decoded, pos = dec_csv_stream(payload, 0)
        self.assertEqual(decoded, raw)
        self.assertEqual(pos, len(payload))

    def test_trailing_zero_gcd_is_lossless(self):
        raw = b'code,amount\nA,1.00\nB,2.00\n'
        payload = enc_csv(raw)
        self.assertIsNotNone(payload)
        decoded, pos = dec_csv_stream(payload, 0)
        self.assertEqual(decoded, raw)
        self.assertEqual(pos, len(payload))

    def test_empty_cells_in_raw_column_roundtrip(self):
        raw = b'k,label\na,foo\nb,\nc,bar\n'
        payload = enc_csv(raw)
        self.assertIsNotNone(payload)
        decoded, pos = dec_csv_stream(payload, 0)
        self.assertEqual(decoded, raw)
        self.assertEqual(pos, len(payload))

    def test_column_limit_is_format_constant(self):
        header = b','.join(b'c%d' % i for i in range(41))
        raw = header + b'\n' + b','.join(b'1' for _ in range(41)) + b'\n'
        self.assertIsNone(enc_csv(raw))

    def test_invalid_kind_rejected(self):
        blob = bytearray()
        put_varint(blob, 0)      # flags
        put_varint(blob, 1)      # column count
        put_varint(blob, 1)      # header length
        blob += b'k'             # header
        put_varint(blob, 1)      # row count
        blob.append(9)           # unsupported kind
        with self.assertRaises(ValueError):
            dec_csv_stream(bytes(blob), 0)

    def test_date_ordinal_roundtrip(self):
        for stamp in (19700101, 20000229, 20240229, 20991231):
            self.assertEqual(from_days(to_days(stamp)), stamp)


if __name__ == '__main__':
    unittest.main()
