# 用法（在 next/ 里）：set-version.py <版本号>。改 Cargo.toml 和 Cargo.lock 里 drifting 自己的版本。
import pathlib, re, sys
v = sys.argv[1]
toml, lock = pathlib.Path("app/drifting/Cargo.toml"), pathlib.Path("Cargo.lock")
for path, pattern in ((toml, r'(?m)^(version = ")[^"]+(")$'), (lock, r'(name = "drifting"\nversion = ")[^"]+(")')):
    text, n = re.subn(pattern, rf'\g<1>{v}\g<2>', path.read_text(encoding="utf-8"), count=1)
    assert n == 1, path
    path.write_text(text, encoding="utf-8", newline="\n")
