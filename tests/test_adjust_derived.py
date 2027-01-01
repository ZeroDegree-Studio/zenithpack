# -*- coding: utf-8 -*-
"""adjust 派生编码回归测试：单文件片段与全市场段往返。"""
import os
import tempfile
import unittest

from qpk.adjust_derived import dec_market, dec_piece, enc_market, enc_piece

_FIELDS = [
    '2024-01-02,sh.600000,10.00,10.10,9.90,10.00,9.90,100,1000.0000,3,1.0,1,1.0,0',
    '2024-01-03,sh.600000,10.00,10.60,10.00,10.50,10.00,100,1000.0000,3,1.0,1,1.0,0',
    '2024-01-04,sh.600000,5.25,5.30,5.15,5.20,5.25,100,1000.0000,3,1.0,1,1.0,0',
    '2024-01-05,sh.600000,5.20,5.40,5.20,5.30,5.20,100,1000.0000,3,1.0,1,1.0,0',
]
_DAILY_HEADER = 'date,code,open,high,low,close,preclose,volume,amount,adjustflag,turn,tradestatus,pctChg,isST'
_ADJ_HEADER = 'code,dividOperateDate,foreAdjustFactor,backAdjustFactor,adjustFactor'


def _write_daily(directory, code):
    body = '\r\n'.join([_DAILY_HEADER] + _FIELDS) + '\r\n'
    with open(os.path.join(directory, 'd_%s.csv' % code), 'wb') as f:
        f.write(body.encode('ascii'))


def _adjust_text(code):
    prefix = '%s.%s' % (code[:2], code[2:])
    rows = [
        '%s,2024-01-02,0.500000,1.000000,1.000000' % prefix,  # sel 0: adjf == back
        '%s,2024-01-03,0.500000,1.000000,0.500000' % prefix,  # sel 1: adjf == fore
        '%s,2024-01-04,1.000000,2.000000,1.000000' % prefix,  # 派生行，sel 1
        '%s,2024-01-05,1.000000,2.000000,1.500000' % prefix,  # 日历内非派生，sel 2
        '%s,2024-01-10,1.000000,2.000000,1.500000' % prefix,  # 日历外，sel 2
    ]
    return (_ADJ_HEADER + '\r\n' + '\r\n'.join(rows) + '\r\n').encode('ascii')


class AdjustDerivedTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix='qpk_adj_test_')
        _write_daily(self.tmp, 'sh600000')
        _write_daily(self.tmp, 'sh600001')

    def tearDown(self):
        for root, _dirs, files in os.walk(self.tmp, topdown=False):
            for f in files:
                os.remove(os.path.join(root, f))
            os.rmdir(root)

    def test_piece_roundtrip(self):
        data = _adjust_text('sh600000')
        daily = os.path.join(self.tmp, 'd_sh600000.csv')
        piece = enc_piece(data, daily, b'sh600000')
        self.assertIsNotNone(piece)
        meta, pieces, info = piece
        dates, kinds, backs, fores, adjfs = (memoryview(p) for p in pieces)
        content, consumed = dec_piece(meta, (dates, kinds, backs, fores, adjfs), info)
        self.assertEqual(content, data)
        self.assertEqual(consumed, 0)

    def test_market_roundtrip_with_prefixed_names(self):
        items = [
            ('股市/adjust/adj_sh600000.csv', _adjust_text('sh600000')),
            ('股市/adjust/adj_sh600001.csv', _adjust_text('sh600001')),
        ]
        result = enc_market(items, self.tmp)
        self.assertIsNotNone(result)
        names, blob = result
        self.assertEqual(names, [n for n, _ in items])
        rebuilt = dec_market(blob, self.tmp)
        for name, data in items:
            key = 'adjust/' + os.path.basename(name)
            self.assertEqual(rebuilt[key], data)

    def test_market_falls_back_when_no_file_is_derivable(self):
        items = [('股市/adjust/adj_sz000001.csv', _adjust_text('sz000001'))]
        self.assertIsNone(enc_market(items, self.tmp))


if __name__ == '__main__':
    unittest.main()
