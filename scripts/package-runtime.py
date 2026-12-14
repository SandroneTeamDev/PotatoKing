import os
import shutil
import stat
from pathlib import Path

root = Path(__file__).resolve().parents[1]
binary = "potatoking.exe" if os.name == "nt" else "potatoking"
target = root / "engine-rust" / "target" / "release" / binary
if not target.is_file():
    raise SystemExit("Build the Rust engine before packaging its runtime")
resources = root / "desktop" / "resources" / "common"
engine_dir = resources / "engine"
if engine_dir.exists():
    shutil.rmtree(engine_dir)
engine_dir.mkdir(parents=True)
shutil.copy2(target, engine_dir / binary)
os.chmod(engine_dir / binary, 0o755)
print("Staged the PotatoKing Rust engine binary for packaging")
