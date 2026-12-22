#!/usr/bin/env python3
"""Independent fractions.Fraction reference; never an OS calculator backend.

Prints one line per expression: the text and, when every integer of the
calculation fits in 128 signed bits, the exact value in billionths (half to
even), its numerator and its denominator. Without the first when the calculator
cannot show the value: it has ten digits before the decimal separator.
"""
import ast
from fractions import Fraction
import random

SCALE = 10**9
LARGEST = 10**19 - 1


class Unknown(Exception):
    pass


def fitting(*integers):
    if any(abs(integer) >= 2**127 for integer in integers):
        raise Unknown


def reference(text):
    text = text.replace(',', '.').strip()

    def node(n):
        if isinstance(n, ast.Constant):
            digits = ast.get_source_segment(text, n)
            fitting(int(digits.replace('.', '')), 10**len(digits.partition('.')[2]))
            return Fraction(digits)
        if isinstance(n, ast.UnaryOp):
            value = node(n.operand)
            return -value if isinstance(n.op, ast.USub) else value
        a, b = node(n.left), node(n.right)
        if isinstance(n.op, ast.Div):
            if not b:
                raise Unknown
            fitting(a.numerator * b.denominator, a.denominator * b.numerator)
            return a / b
        fitting(a.denominator * b.denominator)
        if isinstance(n.op, ast.Mult):
            fitting(a.numerator * b.numerator)
            return a * b
        left, right = a.numerator * b.denominator, b.numerator * a.denominator
        if isinstance(n.op, ast.Sub):
            right = -right
        fitting(left, right, left + right)
        return a + b if isinstance(n.op, ast.Add) else a - b

    try:
        value = node(ast.parse(text, mode='eval').body)
        if abs(value) < 10**10:
            fitting(value.numerator * SCALE)
        billionths = round(value * SCALE)
        if abs(billionths) > LARGEST:
            return [value.numerator, value.denominator]
        return [billionths, value.numerator, value.denominator]
    except Unknown:
        return []


def cases():
    rng = random.Random(0x4558414354)
    special = ['0', '1', '0.0000000005', '0,0000000015', '0.000000001', '1.000000002500000001',
               '9999999999.999999999', '0.12345678901234567890123456789012345678', '33333.123456789012345',
               '(0.0000000004*9999999999*9999999999)', '((1/3+1/3+1/3)*5000000000*2)']

    def generate(depth):
        if depth == 0 or rng.randrange(4) == 0:
            kind = rng.randrange(8)
            if kind == 0:
                return rng.choice(special)
            if kind == 1:
                return f'{rng.randrange(1000)}{rng.choice(".,")}{rng.randrange(10**rng.randrange(1, 13))}'
            return str(rng.randrange(1, 10**rng.randrange(1, 5)))
        inner = generate(depth - 1) + rng.choice(['+', '-', '*', '/', '/', ' / ']) + generate(depth - 1)
        return rng.choice(['', '-', '+ ']) + f'({inner})' if rng.randrange(3) else inner

    drawn = [generate(rng.randrange(1, 5)) for _ in range(8000)]
    return [text for text in drawn if len(text) <= 256]


if __name__ == '__main__':
    for case in cases():
        print(case, *reference(case), sep='\t')
