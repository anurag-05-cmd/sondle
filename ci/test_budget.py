import unittest
from check_budget import LIMIT, validate


class Budget(unittest.TestCase):
    def test_no_partial_pass_and_no_rounding(self):
        for ws, private, partial in [(LIMIT+1, 1, 0), (1, LIMIT+1, 0), (1, 1, 1)]:
            with self.assertRaises(ValueError):
                validate(dict(tree_ws={"peak_bytes":ws}, tree_private={"peak_bytes":private}, partial=partial))
        validate(dict(tree_ws={"peak_bytes":LIMIT}, tree_private={"peak_bytes":LIMIT}, partial=0))
