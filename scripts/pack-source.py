"""Build the local source snapshot, then check it offline before distribution."""

from pathlib import Path
import os
import re
import subprocess
import tempfile
import zipfile


ROOT = Path(__file__).resolve().parents[1]
PORTAL = Path("repos/onza-docs")
BLOCKED = re.compile(
    r"(^|/)(\.env.*|.*\.(pem|key|p12|pfx|jks|keystore)|credentials.*|\.npmrc|"
    r"\.git|\.aether-data|\.onza-data|\.smoke-data|node_modules|target)(/|$)",
    re.IGNORECASE,
)


def source_files(base):
    names = subprocess.check_output(
        ["git", "-C", str(base), "ls-files", "-co", "--exclude-standard", "-z"]
    ).decode().split("\0")
    for name in names:
        if not name or name.startswith("dist/") or name.endswith(".vsix"):
            continue
        if base == PORTAL and name in {"app.js", "index.html", "styles.css"}:
            continue
        candidate = base / name
        if not candidate.is_file():
            continue
        if BLOCKED.search(name) or candidate.resolve() != ROOT / candidate:
            raise ValueError("Unexpected path in the source snapshot")
        yield candidate


def main():
    os.chdir(ROOT)
    # Cargo.lock is ignored in the checkout but needed by cargo --locked.
    lock = Path("Cargo.lock")
    if lock.is_symlink() or not lock.is_file():
        raise ValueError("Build the compiler before packaging the sources")
    paths = {lock, *source_files(Path("."))}
    if any((PORTAL / f"docs.{ext}").is_file() for ext in ("smoke", "oz")):
        paths.update(source_files(PORTAL))
    target = ROOT / "target"
    target.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target) as temp:
        archive = Path(temp) / "smoke-fuentes.zip"
        folder = "smoke-fuentes"
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as output:
            for file in sorted(paths):
                output.write(file, folder + "/" + file.as_posix())
        with zipfile.ZipFile(archive) as package:
            package.extractall(temp)
        subprocess.run(
            ["cargo", "check", "--offline", "--locked", "--all-targets"],
            cwd=Path(temp) / folder,
            env={**os.environ, "CARGO_TARGET_DIR": str(Path(temp) / "check")},
            check=True,
        )
        archive.replace(target / archive.name)
    print(len(paths), "source files checked offline")


if __name__ == "__main__":
    main()
