"""逐类对账的结果里只留下没见过的差别：known.py <reconcile.json> <书库名>。有就退出 1。"""
import json, sys
# 看过、解释得了的（2026-12-28 本机测过，2026-12-29 演练又见到同样几条）
KNOWN = {
    # 内容相同的 36 个文件在新库里合成 6 份；种子没写旧库的待办表
    "stress": {"文件：大小、哈希、尺寸": 30, "文件：新库磁盘上的字节": 30, "从正文生成的待办：条数": 1},
    # 0.1 的待办表是空的，待办是从正文里现算的
    "yj-wide": {"从正文生成的待办：条数": 1},
    # 故意造的坏日子 2026-02-31
    "yj-damaged": {"写作日（最近 400 天）": 1},
}
found = json.load(open(sys.argv[1], encoding="utf-8"))
allowed = KNOWN.get(sys.argv[2], {})
bad = 0
for kind, r in found.items():
    n = len(r["diff"])
    if n and n != allowed.get(kind):
        bad = 1
        print(f"没见过的差别：{kind}：{n} 条", json.dumps(r["diff"][:3], ensure_ascii=False))
    elif n:
        print(f"已知差别：{kind}：{n} 条")
sys.exit(bad)
