import unittest

from benchmark_paddleocr import latency_stats


class BenchmarkTests(unittest.TestCase):
    def test_percentiles_use_nearest_rank(self):
        for samples, p50, p95 in [
            ([1, 2, 3, 4], 2, 4),
            (list(range(20, 0, -1)), 10, 19),
            ([0], 0, 0),
            ([3, 1, 2], 2, 3),
        ]:
            with self.subTest(samples=samples):
                stats = latency_stats(samples)
                self.assertEqual((stats["p50"], stats["p95"]), (p50, p95))


if __name__ == "__main__":
    unittest.main()
