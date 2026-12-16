"""``fcmd.api`` 的契约测试：只依赖标准库，不联网（H7）。"""

from __future__ import annotations

import hashlib
import os
import tempfile
import unittest
from pathlib import Path

import fcmd
from fcmd import api


class ApiTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls._tmp = tempfile.TemporaryDirectory(prefix="fcmd-api-")
        root = Path(cls._tmp.name)
        cls.home = root / "home"
        cls.home.mkdir()
        cls.sample = root / "sample.txt"
        cls.sample.write_bytes(b"alpha\nbeta\n")
        cls._old_home = os.environ.get("FCMD_HOME")
        os.environ["FCMD_HOME"] = str(cls.home)

    @classmethod
    def tearDownClass(cls) -> None:
        if cls._old_home is None:
            os.environ.pop("FCMD_HOME", None)
        else:
            os.environ["FCMD_HOME"] = cls._old_home
        cls._tmp.cleanup()

    def test_tools_envelope(self) -> None:
        result = api.call("tools")
        self.assertTrue(result.ok)
        self.assertTrue(result)
        self.assertEqual(result.tool, "tools")
        self.assertEqual(result.version, fcmd.__version__)
        self.assertEqual(result.exit_code, 0)
        names = [tool["name"] for tool in result.data["tools"]]
        self.assertIn("hash", names)
        self.assertIn("tools", names)

    def test_hash_matches_hashlib(self) -> None:
        result = api.hash(self.sample)
        self.assertTrue(result.ok)
        expected = hashlib.sha256(self.sample.read_bytes()).hexdigest()
        self.assertEqual(result.data["items"][0]["digest"], expected)
        self.assertEqual(result.data["items"][0]["source"], self.sample.as_posix())

    def test_hash_from_stdin(self) -> None:
        result = api.hash(stdin=b"abc")
        self.assertTrue(result.ok)
        self.assertEqual(
            result.data["items"][0]["digest"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        )

    def test_hash_missing_file_maps_error_kind(self) -> None:
        result = api.hash(self.home / "missing.txt")
        self.assertFalse(result.ok)
        self.assertFalse(result)
        self.assertEqual(result.exit_code, 1)
        self.assertIsNone(result.data)
        self.assertEqual(result.error.kind, "failure")
        self.assertTrue(result.error.message)

    def test_json_invalid_is_data_error(self) -> None:
        result = api.json_document(text="{bad")
        self.assertFalse(result.ok)
        self.assertEqual(result.exit_code, 4)
        self.assertEqual(result.error.kind, "data")
        self.assertIn("JSON", result.error.message)

    def test_json_compact_returns_value(self) -> None:
        result = api.json_document(text='{"a": 1, "b": [2, 3]}', compact=True)
        self.assertTrue(result.ok)
        self.assertEqual(result.data["value"], {"a": 1, "b": [2, 3]})

    def test_wc_counts(self) -> None:
        result = api.wc(self.sample)
        self.assertTrue(result.ok)
        self.assertEqual(result.data["total"], {"lines": 2, "words": 2, "bytes": 11})

    def test_usage_error_has_no_envelope(self) -> None:
        with self.assertRaises(RuntimeError):
            api.call("no-such-tool")


if __name__ == "__main__":
    unittest.main()