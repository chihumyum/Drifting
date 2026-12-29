// 官方 MCP SDK 的客户端，按剧本一行一行做，每做一步打印一行 JSON。
// 用法：MCP_SDK=<…/@modelcontextprotocol/sdk> node mcp_client.mjs <连接文件> < 剧本.jsonl
// 剧本每行一个：
//   {"op":"info"}                              服务名和 instructions
//   {"op":"list"}  {"op":"list","full":true}   工具数（full 连名字、Schema 一起）
//   {"op":"call","name":"book.get","arguments":{…}}
//   {"op":"together","calls":[{…},{…}]}        同时发
//   {"op":"sleep","ms":1000}  {"op":"wait","file":"/…/go"}   等一会／等这个文件出现
import { createInterface } from 'node:readline'
import { existsSync } from 'node:fs'
const sdk = process.env.MCP_SDK
const { Client } = await import(`${sdk}/dist/esm/client/index.js`)
const { StdioClientTransport } = await import(`${sdk}/dist/esm/client/stdio.js`)
const { ToolListChangedNotificationSchema } = await import(`${sdk}/dist/esm/types.js`)
const say = (row) => console.log(JSON.stringify({ t: Date.now(), ...row }))
const pause = (ms) => new Promise((done) => setTimeout(done, ms))
const command = process.env.MCP_COMMAND || process.env.E2E_APP
const args = process.argv.length > 3 ? process.argv.slice(2) : ['--mcp', '--connection', process.argv[2]]
const transport = new StdioClientTransport({ command, args, stderr: 'pipe', env: { ...process.env } })
transport.stderr?.on('data', (data) => say({ stderr: String(data).trim() }))
const client = new Client({ name: 'e2e-client', version: '1' })
client.setNotificationHandler(ToolListChangedNotificationSchema, () => say({ event: 'list_changed' }))
client.onclose = () => say({ event: 'closed' })
try { await client.connect(transport) } catch (error) { say({ connect: String(error) }); process.exit(1) }
say({ event: 'connected', pid: transport.pid })
const call = async ({ name, arguments: input }) => {
  const from = Date.now()
  try {
    const r = await client.callTool({ name, arguments: input ?? {} }, undefined, { timeout: 120000 })
    const text = r.content?.[0]?.text ?? ''
    let value = text; try { value = JSON.parse(text) } catch {}
    return { call: name, ms: Date.now() - from, isError: r.isError === true, value }
  } catch (error) { return { call: name, ms: Date.now() - from, thrown: String(error) } }
}
for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue
  const step = JSON.parse(line)
  if (step.op === 'info') say({ server: client.getServerVersion(), capabilities: client.getServerCapabilities(), instructions: client.getInstructions() })
  else if (step.op === 'list') {
    try { const { tools, nextCursor } = await client.listTools(); say({ tools: tools.length, nextCursor, ...(step.full ? { all: tools } : {}) }) } catch (error) { say({ list: String(error) }) }
  } else if (step.op === 'call') say(await call(step))
  else if (step.op === 'together') for (const row of await Promise.all(step.calls.map(call))) say(row)
  else if (step.op === 'sleep') await pause(step.ms)
  else if (step.op === 'wait') { say({ waiting: step.file }); while (!existsSync(step.file)) await pause(200) }
}
await client.close(); process.exit(0)
