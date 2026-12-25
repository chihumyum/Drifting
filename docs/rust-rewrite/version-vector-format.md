# 版本向量的规范编码

2026-12-25。`next/` 客户端和 Hosted 服务端共用。协议里凡是写 vv 的地方都是这个格式。

一篇 Loro 文档的版本向量（vv）说的是「每个写入方（peer）的操作我有到第几条」。两边要按字节比较它，所以相等的 vv 必须编出相同的字节。Loro 自带的 `VersionVector::encode()` 做不到：它按哈希表的顺序写，同一篇文档重新载入以后，约 5%–20% 的情况编出另一串字节。

## 字节

| 位置 | 类型 | 内容 |
| --- | --- | --- |
| 0 | `u32` 小端 | 条数 `n` |
| 4 + 12·i | `u64` 小端 | 第 i 条的 peer id |
| 12 + 12·i | `i32` 小端 | 第 i 条的计数（不含端）：有这个 peer 的第 `0` 到 `计数 − 1` 条操作 |

- 总长恰好是 `4 + 12·n`。空的 vv 是四个零字节。
- 按 peer id 的**无符号**数值严格升序，不重复。
- 计数大于 0。计数为 0 的 peer 等于没有，不写。
- 没有版本号：格式跟着协议的版本走。

在网络上用 base64url、不加填充：空的 vv 是 `AAAAAA`。

## 解码时要拒绝的

长度和条数对不上（短了、长了、不足四个字节）；peer 乱序或重复；计数不是正数。先核对长度，再按条数分配内存。

JavaScript 的 `number` 放不下 peer id，要用 `BigInt`（`DataView.getBigUint64(offset, true)`），比较和做表的键也都用它。

## 运算

设 `end(v, p)` 是 `v` 里 `p` 的计数，没有就是 0。

- 并集：每个出现过的 peer 取两边较大的计数。
- `a` 覆盖 `b`：`b` 里每个 peer 都有 `end(a, p) >= end(b, p)`。空的 vv 被任何 vv 覆盖。
- 缺口（`have` 比 `want` 少什么）：`end(have, p) < end(want, p)` 的 peer，各缺 `[end(have, p), end(want, p))` 这一段，按 peer 升序列出。没有缺口等于覆盖。

## 测试向量

[`next/crates/dr-store/tests/fixtures/vv-vectors.json`](../../next/crates/dr-store/tests/fixtures/vv-vectors.json)，服务端复制一份。peer 写成十进制字符串。

- `encode`：`entries`（顺序是打乱的）编出 `hex` 和 `base64url`，解码再编码还是同一串。
- `invalid`：每一条都必须拒绝。
- `relations`：`a`、`b` 的并集、两个方向的覆盖、`a` 比 `b` 少的缺口（`[peer, 从, 到)`）。

客户端实现在 `next/crates/dr-store/src/vv.rs`，测试在 `next/crates/dr-store/tests/vv.rs`。改格式要两边和这份向量一起改。
