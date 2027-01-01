"""导入以后的新书库里有没有混进新版自带的示例书：own_samples.py <资料夹>。只读；混进来了、或者还没搬完，就退出 1。"""
import json, pathlib, shutil, sqlite3, sys, tempfile

own = pathlib.Path(sys.argv[1])
registry = json.loads((own / "libraries.json").read_text(encoding="utf-8"))
library = own / next(e["path"] for e in registry["entries"] if e["id"] == registry["activeId"])
# 自带的两本，id 写死在 next/crates/dr-samples；0.1 的示例书导入后是别的 id
OWN = {"019a3f62-5400-7bcf-af5b-93425be50cd9", "019a3f62-5400-7b61-89fb-7634b73043dc"}
with tempfile.TemporaryDirectory() as t:
    for f in library.glob("library.sqlite*"):
        shutil.copy(f, t)
    db = sqlite3.connect(pathlib.Path(t) / "library.sqlite")
    books = {b for (b,) in db.execute("select book_id from loro_doc where kind = 'book'")}
    db.close()
moving = (registry.get("settling") or {}).get("moveIn")
print(f"{library.name}：{len(books)} 本，其中自带的 {len(books & OWN)} 本；还在搬：{bool(moving)}")
sys.exit(1 if books & OWN or moving else 0)
