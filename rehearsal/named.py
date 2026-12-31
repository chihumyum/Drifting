"""新库里 App 自己起的名字是不是界面语言：named.py <语言> <dr-cli> <新库目录>。只读；不是就退出 1。"""
import json, pathlib, re, subprocess, sys, tempfile
lang, cli, library = sys.argv[1:4]
NAMES = json.loads(pathlib.Path("next/crates/dr-doc/src/v3/novel_names.json").read_text(encoding="utf-8")).get(lang, {})
OWN = json.loads(pathlib.Path("next/crates/dr-samples/src/v3/names.json").read_text(encoding="utf-8")).get(lang, {})
say = lambda key: NAMES.get(key, key.split(".", 1)[1])

def ask(steps):
    f = pathlib.Path(tempfile.mkdtemp(prefix="named-")) / "s.json"
    f.write_text(json.dumps({"steps": [{"call": c, "input": i, "save": n} for n, c, i in steps]}, ensure_ascii=False), encoding="utf-8")
    r = subprocess.run([cli, "workspace", "scenario", str(f), "--library", library], capture_output=True, text=True, encoding="utf-8")
    if r.returncode: sys.exit(f"查新库失败：{r.stderr[-800:]}")
    return json.loads(next(l for l in reversed(r.stdout.split("\n")) if l.startswith("saved: "))[7:])

bad = 0
def expect(what, holds, found):
    global bad
    if not holds: bad = 1
    print("一致" if holds else "不同", what, json.dumps(found, ensure_ascii=False))

for book in [b["id"] for b in ask([("b", "book.list", {})])["b"]]:
    b = {"book": book}
    got = ask([("e", "entry.list", {**b, "all": True}), ("t", "entry_template.list", b), ("v", "timeline_view.list", b), ("p", "project.get", b)])
    roots = [e["title"] for e in got["e"] if not e["parent"]]
    want = [say(f"entry.{x}") for x in ("书稿", "构想", "要素", "故事线")]
    expect("最外层的几层", set(want) <= set(roots) and set(roots) <= {*want, OWN.get("text_materials", "文本素材")}, roots)
    expect("时间线", got["v"][0]["name"] == say("view.叙事时间线"), got["v"][0]["name"])
    names = {t["id"]: t["name"] for t in got["t"]}
    ours = {i: n for i, n in names.items() if f"template.{i}" in NAMES}
    expect("条目模板", all(n == NAMES[f"template.{i}"] for i, n in ours.items()), ours)
    if lang not in ("zh-CN", "zh-TW", "ja"):
        built_in = [t for t in got["t"] if t["id"].startswith("tpl-")]
        han = re.findall(r'[^"]*[\u3400-\u9fff][^"]*', json.dumps([built_in, got["p"].get("agent"), got["p"].get("source")], ensure_ascii=False))
        expect("自带的模板和写给 Agent 的话里没有汉字", not han, han[:5])
sys.exit(bad)
