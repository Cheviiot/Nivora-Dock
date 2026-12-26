"""Prepare persistent GNOME RDP credentials before starting the session."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def openssl(*args):
    return subprocess.run(["openssl", *args], stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True).stdout


def prepare(root):
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    key, cert = root / "tls.key", root / "tls.crt"
    for path in (key, cert):
        if path.is_symlink() or (path.exists() and not path.is_file()):
            raise ValueError(f"Expected regular file: {path}")
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        signing_key = key
        try:
            openssl("pkey", "-in", key, "-passin", "pass:", "-check", "-noout")
            public = openssl("pkey", "-in", key, "-passin", "pass:", "-pubout")
        except subprocess.CalledProcessError:
            signing_key = Path(tmp) / key.name
            openssl("genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:3072", "-out", signing_key)
            public = openssl("pkey", "-in", signing_key, "-pubout")
        try:
            openssl("x509", "-in", cert, "-checkend", "86400", "-noout")
            if openssl("x509", "-in", cert, "-pubkey", "-noout") == public:
                key.chmod(0o600)
                return
        except subprocess.CalledProcessError:
            pass
        replacement = Path(tmp) / cert.name
        openssl("req", "-x509", "-key", signing_key, "-days", "365",
                "-subj", "/CN=gnome-desktop", "-out", replacement)
        if openssl("x509", "-in", replacement, "-pubkey", "-noout") != public:
            raise RuntimeError("Generated certificate does not match the RDP key")
        changes = [(replacement, cert)]
        if signing_key != key:
            changes.insert(0, (signing_key, key))
        previous = [dst for _, dst in changes if dst.exists()]
        if previous:
            backup = Path(tempfile.mkdtemp(prefix="previous-", dir=root))
            for path in previous:
                shutil.copyfile(path, backup / path.name)
            print(f"RDP certificate changed. Previous files saved in {backup}", file=sys.stderr)
        for src, dst in changes:
            src.chmod(0o600)
            src.replace(dst)
        key.chmod(0o600)


if __name__ == "__main__":
    os.umask(0o077)
    prepare(Path(sys.argv[1]))
