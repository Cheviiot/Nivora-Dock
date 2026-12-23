"""Initialize upstream Devolutions Gateway without its PowerShell launcher."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
from argon2 import PasswordHasher
from argon2.exceptions import VerificationError, InvalidHashError

os.umask(0o077)
password = os.environ["RDP_PASSWORD"]
if not password:
    raise SystemExit("An RDP password is required")
root = Path(os.environ.get("DGATEWAY_CONFIG_PATH", "/var/lib/gateway"))
root.mkdir(mode=0o700, parents=True, exist_ok=True)
root.chmod(0o700)

def atomic(name, value):
    with tempfile.NamedTemporaryFile(mode="w", dir=root, delete=False) as f:
        f.write(value)
        f.flush()
        os.fsync(f.fileno())
        temporary = Path(f.name)
    temporary.chmod(0o600)
    temporary.replace(root / name)

key, pub = root / "provisioner.key", root / "provisioner.pem"
if key.exists() != pub.exists():
    raise SystemExit("Incomplete gateway key pair; recover from backup")
if not key.exists():
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        k, p = Path(tmp) / "key", Path(tmp) / "pub"
        subprocess.run(["openssl", "genpkey", "-algorithm", "RSA",
                        "-pkeyopt", "rsa_keygen_bits:2048", "-out", str(k)],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["openssl", "pkey", "-in", str(k), "-pubout", "-out", str(p)], check=True)
        atomic("provisioner.key", k.read_text())
        atomic("provisioner.pem", p.read_text())
key.chmod(0o600)
pub.chmod(0o600)
hasher = PasswordHasher(time_cost=2, memory_cost=19456, parallelism=1)
users = root / "users.txt"
existing = users.read_text().strip() if users.exists() else ""
valid = False
if existing.startswith("desktop:") and "\n" not in existing:
    try:
        valid = hasher.verify(existing.split(":", 1)[1], password)
    except (VerificationError, InvalidHashError):
        pass
if not valid:
    atomic("users.txt", "desktop:" + hasher.hash(password) + "\n")
users.chmod(0o600)
atomic("gateway.json", json.dumps({
    "Hostname": "gateway",
    "ProvisionerPublicKeyFile": "provisioner.pem",
    "ProvisionerPrivateKeyFile": "provisioner.key",
    "Listeners": [{"InternalUrl": "http://*:7171", "ExternalUrl": "http://*:7171"}],
    "WebApp": {"Enabled": True, "Authentication": "Custom"}
}, indent=2) + "\n")
