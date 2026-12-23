import unittest

from polip import model

TEXT = """# define edges
set E := { <1,2>,<2,3>,<3,1>,<2,1> };
# define weights
param W[E] := <1,2> 1,<2,3> -
1,<3,1> 1,<2,1> -1 ;
param nodes := 4;
"""


class Model(unittest.TestCase):
    # Pairs merge and zero weights vanish.
    def test_pair_merge(self):
        """A pair listed twice adds its weights; a split '- 1' is read as −1."""
        n, w = model(TEXT)
        self.assertEqual(n, 4)
        self.assertEqual(w, {(1, 2): -1, (0, 2): 1})


if __name__ == "__main__":
    unittest.main()
