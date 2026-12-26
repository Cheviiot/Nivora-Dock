from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import rdp_tls


class DesktopCertificates(unittest.TestCase):
    def test_recovery(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            key, cert = root / "tls.key", root / "tls.crt"
            rdp_tls.prepare(root)
            original = key.read_bytes(), cert.read_bytes()
            rdp_tls.prepare(root)
            self.assertEqual(original, (key.read_bytes(), cert.read_bytes()))
            cert.unlink()
            rdp_tls.prepare(root)
            self.assertEqual(original[0], key.read_bytes())
            key.unlink()
            rdp_tls.prepare(root)
            self.assertNotEqual(original[0], key.read_bytes())
            cert.write_bytes(original[1])
            rdp_tls.prepare(root)
            self.assertEqual(rdp_tls.openssl("pkey", "-in", key, "-pubout"),
                             rdp_tls.openssl("x509", "-in", cert, "-noout", "-pubkey"))
            key.write_bytes(b"truncated")
            rdp_tls.prepare(root)
            self.assertTrue(any(p.read_bytes() == b"truncated" for p in root.glob("previous-*/tls.key")))
            self.assertEqual(key.stat().st_mode & 0o777, 0o600)
            cert.write_bytes(b"bad")
            with patch("rdp_tls.openssl", side_effect=OSError("unavailable")):
                with self.assertRaises(OSError):
                    rdp_tls.prepare(root)
            self.assertEqual(cert.read_bytes(), b"bad")
