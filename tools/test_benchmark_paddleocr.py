from importlib.util import find_spec
from io import BytesIO
import unittest

from benchmark_paddleocr import latency_stats, read_image


class BenchmarkTests(unittest.TestCase):
    @unittest.skipUnless(find_spec("PIL") and find_spec("numpy"), "requires PaddleOCR image dependencies")
    def test_transparent_png_matches_desktop_in_bgr_order(self):
        from PIL import Image

        image = Image.new("RGBA", (3, 1))
        image.putdata([(1, 2, 3, 0), (0, 100, 255, 128), (12, 34, 56, 255)])
        data = BytesIO()
        image.save(data, "PNG")
        self.assertEqual(read_image(data).tolist(), [[[255, 255, 255], [255, 177, 127], [56, 34, 12]]])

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
