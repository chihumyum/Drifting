#!/usr/bin/env python3
# 用法：reconcile.py <旧库的 .db 副本> <旧库根（有 assets/）或 -> <新库目录> <dr-cli> [结果.json]
# 只读。不用导入器的任何代码：旧库直接查 SQL，新库只经公开的查询命令。有一处不同就退出 1。
import collections, hashlib, json, os, pathlib, sqlite3, subprocess, sys, tempfile
ASSOC = os.environ.get('ASSOCIATION', '关联')   # 自带的那种关系，在新库界面语言里的名字
old_db, old_root, new_lib, cli = sys.argv[1:5]
db = sqlite3.connect(f'file:{pathlib.Path(old_db).resolve()}?mode=ro', uri=True); db.row_factory = sqlite3.Row
has = {r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table'")}
q = lambda sql, *a: [dict(r) for r in db.execute(sql, a)]
J = lambda s, d=None: json.loads(s) if s else d
out = collections.OrderedDict()

def ask(steps):                                  # 一份副本上连着问完，别每问一次就复制一次库
    f = pathlib.Path(tempfile.mkdtemp(prefix='e2e-rec-')) / 's.json'
    f.write_text(json.dumps({'steps': [{'call': c, 'input': i, 'save': n} for n, c, i in steps]}, ensure_ascii=False))
    r = subprocess.run([cli, 'workspace', 'scenario', str(f), '--library', new_lib], capture_output=True, text=True)
    if r.returncode: sys.exit(f'查新库失败：{r.stderr[-800:]}')
    line = next(l for l in reversed(r.stdout.split('\n')) if l.startswith('saved: '))
    return json.loads(line[7:])

def cmp(kind, old, new):                         # old / new：{键: 值}
    o = out.setdefault(kind, {'old': 0, 'new': 0, 'diff': []})
    o['old'] += len(old); o['new'] += len(new)
    for k in sorted(set(old) | set(new), key=str):
        a, b = old.get(k, '〈没有〉'), new.get(k, '〈没有〉')
        if a != b: o['diff'].append({'key': str(k), 'old': a, 'new': b})

LEAF = {'paragraph', 'heading', 'codeBlock'}
def lines(node):                                 # 编辑器 JSON → 每段的文字；表格、素材嵌入不算，空段不算
    res = []
    def inline(n): return n.get('text', '') if n['type'] == 'text' else '\n' if n['type'] == 'hardBreak' else ''.join(map(inline, n.get('content', []) or []))
    def walk(n):
        if n.get('type') == 'table': return
        if n.get('type') in LEAF: res.extend(inline(n).split('\n'))
        else: [walk(c) for c in n.get('content', []) or []]
    if isinstance(node, dict): walk(node)
    return [s for s in res if s]
def newlines(ps): return [s for p in ps if '[embed:' not in (p.get('markdown') or '') for s in p['text'].replace('\u2028', '\n').split('\n') if s]
plain = lambda s: '\n'.join(lines(J(s, {}))) if s and s.lstrip().startswith('{') else (s or '')
T = lambda b: b['text'] if isinstance(b, dict) else (b or '')

books_old = q('SELECT * FROM project')
top = ask([('all', 'book.list', {'trashed': True})])['all']
known = {b['id'] for b in top}
cmp('书：书名、简介、是否在最近删除', {b['id']: [b['name'], b['summary'] or '', bool(b['deleted_at'])] for b in books_old},
    {b['id']: [b['name'], b['summary'], b['trashed']] for b in top if b['id'] in {x['id'] for x in books_old}})

for bk in books_old:
    B = bk['id']; w = lambda t, extra='': q(f'SELECT * FROM {t} WHERE project_id=? {extra}', B)
    if B not in known: continue
    if bk['deleted_at']: out.setdefault('最近删除里的书（只核对书名，恢复以后再跑一遍）', {'old': 0, 'new': 0, 'diff': []})['old'] += 1; continue
    nodes, elements, cats, lines_ = w('book_node'), w('element'), w('element_category'), w('storylines')
    groups, acts, marks = w('drift_group'), w('book_act'), w('timeline_marker')
    items, folders, assets = w('library_item'), w('material_folder'), w('project_asset')
    text_items = [m for m in items if m['kind'] == 'text']
    grids = {g['node_id']: g for g in q('SELECT d.* FROM plot_grid_document d JOIN book_node n ON n.id=d.node_id WHERE n.project_id=?', B)}
    live = lambda rows: [r for r in rows if not r['deleted_at']]
    hist = w('entity_snapshot_history')
    owners = [n['id'] for n in live(nodes)] + [m['id'] for m in text_items] + [r['id'] for r in live(elements) + live(cats) + live(lines_)]
    b = {'book': B}
    S = [('entries', 'entry.list', {**b, 'all': True, 'trashed': True}), ('comments', 'comment.list', b), ('rel', 'relation_type.list', b),
         ('mem', 'membership.list', b), ('views', 'timeline_view.list', b), ('memory', 'memory.list', {**b, 'removed': True}), ('facts', 'fact.list', b),
         ('assets', 'asset.list', {**b, 'trashed': True}), ('folders', 'asset_folder.list', {**b, 'trashed': True}), ('templates', 'entry_template.list', b)]
    S += [('p' + i.replace('-', ''), 'module.read_prose', {**b, 'owner': i, 'module': 'mod-prose'}) for i in [n['id'] for n in live(nodes)] + [m['id'] for m in text_items]]
    S += [('g' + i.replace('-', ''), 'module.read', {**b, 'entry': i, 'module': 'mod-plot-grid'}) for i in grids if i in {n['id'] for n in live(nodes)}]
    S += [('t' + e['id'].replace('-', ''), 'module.read', {**b, 'entry': e['id'], 'module': 'mod-patches'}) for e in live(elements)]
    S += [('h' + i.replace('-', ''), 'entry_snapshot.list', {**b, 'entry': i}) for i in sorted({h['entity_id'] for h in hist} & set(owners))]
    N = ask(S); E = {e['id']: e for e in N['entries']}
    F = lambda i, k: E[i]['fields'].get('mod-fields', {}).get(k)
    kv = collections.defaultdict(list)
    for r in w('entity_kv_entry'): kv[(r['owner_kind'], r['owner_id'], r['namespace'])].append((r['key'], r['value']))

    fits = {'chapter': {'draft', 'finished', 'discarded'}, 'drift': {'drifting', 'resting'}}; base = {'chapter': 'draft', 'drift': 'drifting'}
    st = lambda n: n['writing_status'] if n['writing_status'] in fits.get(n['kind'], ()) else base.get(n['kind'], 'drifting')
    cmp('章节与构想：标题、梗概、状态、最近删除、自动链接', {n['id']: [n['title'], n['summary'], st(n), bool(n['deleted_at']), True] for n in nodes},
        {n['id']: [E[n['id']]['title'], F(n['id'], 'summary') or '', F(n['id'], 'status'), E[n['id']]['deleted_at'] is not None, E[n['id']]['auto_link']] for n in nodes if n['id'] in E})
    chap = sorted((n for n in nodes if n['kind'] == 'chapter'), key=lambda n: (n['book_order'] is not None, n['book_order'] or 0, n['id']))
    act_ids = {a['id'] for a in acts}; kids = collections.defaultdict(list)
    for e in N['entries']: kids[e['parent']].append(e)
    for v in kids.values(): v.sort(key=lambda e: e['pos'])
    root = next(e['id'] for e in N['entries'] if e['template'] == 'tpl-manuscript' and e['parent'] is None)
    def walk(p): return [x for e in kids[p] for x in ([e['id']] + walk(e['id']))]
    order = [i for i in walk(root) if i in {c['id'] for c in chap}]
    cmp('章节的书序', {B: [c['id'] for c in chap]}, {B: order})
    gid = {g['id'] for g in groups}
    ideas = next(e['id'] for e in N['entries'] if e['template'] == 'tpl-ideas' and e['parent'] is None)
    up = lambda x: x if x in gid else ideas
    cmp('构想分组：名字、颜色、上级', {g['id']: [g['name'], g['color'] or None, up(g['parent_group_id'])] for g in groups},
        {g['id']: [E[g['id']]['title'], F(g['id'], 'color') or None, E[g['id']]['parent']] for g in groups if g['id'] in E})
    dr = [n for n in nodes if n['kind'] != 'chapter']
    cmp('构想住在哪个分组', {n['id']: up(n['drift_group_id']) for n in dr}, {n['id']: E[n['id']]['parent'] for n in dr if n['id'] in E})

    pairs = lambda i: sorted((k['key'], k['value']) for m in E[i]['kv'].values() for k in m)
    tf = {c['id']: {} for c in cats}
    for t in N['templates']:
        for m in t['modules']:
            if m['id'] == 'mod-fields': tf[t['id']] = {f['id']: f['name'] for f in m['config']['defs']}
    def facts_of(i):
        own = [(tf.get(E[i]['template'], {}).get(k), v) for k, v in E[i]['fields'].get('mod-fields', {}).items() if k not in ('summary', 'status', 'color', 'aliases', 'portrait')]
        return sorted([list(p) for p in pairs(i)] + [[k, v] for k, v in own if v not in (None, '')])
    cmp('要素：名字、简介、别名、立绘、最近删除', {e['id']: [e['name'], e['summary'] or '', sorted(set(J(e['aliases_json'], []))), e['portrait_asset_id'], bool(e['deleted_at'])] for e in elements},
        {e['id']: [E[e['id']]['title'], F(e['id'], 'summary') or '', sorted(F(e['id'], 'aliases') or []), F(e['id'], 'portrait'), E[e['id']]['deleted_at'] is not None] for e in elements if e['id'] in E})
    cmp('要素的字段与键值', {e['id']: sorted(list(p) for p in kv[('element', e['id'], 'facts')] if p[1] != '') for e in elements}, {e['id']: [p for p in facts_of(e['id']) if p[1] != ''] for e in elements if e['id'] in E})
    lc = {c['id'] for c in live(cats)}
    def home(i):                                 # 往上找到分类那一层，途中的一层是旧版的分组
        p, g = E[i]['parent'], None
        while p and E[p]['template'] == 'tpl-group': g, p = E[p]['title'], E[p]['parent']
        return [p if p in lc or p in {c['id'] for c in cats} else '未分类', g]
    cmp('要素住在哪个分类、哪个分组', {e['id']: [e['category_id'] if e['category_id'] in lc else '未分类', e['group_name'] or None] for e in live(elements)}, {e['id']: home(e['id']) for e in live(elements) if e['id'] in E})
    cmp('分类：名字、颜色、最近删除', {c['id']: [c['name'], c['color'] or '', bool(c['deleted_at'])] for c in cats}, {c['id']: [E[c['id']]['title'], F(c['id'], 'color') or '', E[c['id']]['deleted_at'] is not None] for c in cats if c['id'] in E})
    cmp('故事线：名字、颜色、简介、最近删除、键值', {s['id']: [s['name'], s['color'] or '', s['summary'] or '', bool(s['deleted_at']), sorted(list(p) for p in kv[('storyline', s['id'], 'facts')])] for s in lines_},
        {s['id']: [E[s['id']]['title'], F(s['id'], 'color') or '', F(s['id'], 'summary') or '', E[s['id']]['deleted_at'] is not None, [list(p) for p in pairs(s['id'])]] for s in lines_ if s['id'] in E})
    cmp('项目设定', {f"{i}": list(p) for i, p in enumerate(sorted(x for k, v in kv.items() if k[0] == 'project' and k[2] == 'facts' for x in v))}, {f"{i}": list(p) for i, p in enumerate(sorted((f['key'], f['value']) for f in N['facts']))})

    ll, ln = {s['id'] for s in live(lines_)}, {n['id'] for n in live(nodes)}
    link = q('SELECT l.* FROM node_storyline_link l JOIN book_node n ON n.id=l.node_id WHERE n.project_id=?', B)
    cmp('章节、构想挂在哪条故事线', {(l['storyline_id'], l['node_id']): 1 for l in link if l['storyline_id'] in ll and l['node_id'] in ln}, {(m['host'], m['member']): 1 for m in N['mem'] if m['host'] in ll})
    cmp('主故事线', {l['node_id']: l['storyline_id'] for l in link if l['is_primary']}, {n['id']: E[n['id']]['primary'] for n in nodes if n['id'] in E and E[n['id']]['primary']})
    V = N['views'][0]; at = {p['entry']: p['at'] for p in V['placements']}; pin = {p['id']: p for p in V['pins']}
    onlane = lambda n: not [l for l in link if l['node_id'] == n['id']] or [l for l in link if l['node_id'] == n['id'] and l['storyline_id'] in ll]
    pl = [n for n in live(nodes) if n['narrative_order'] is not None and onlane(n)]
    seq = lambda rows, key: [sorted(i for i, k in rows if k == v) for v in sorted({k for _, k in rows})]
    want = seq([(n['id'], n['narrative_order']) for n in pl], 0); flat = [i for g in want for i in g]
    cmp('叙事先后（旧版并列的几张不论先后）', {B: want}, {B: [sorted(sorted(flat, key=lambda i: (at.get(i, 1e18), i))[a:a + len(g)]) for a, g in zip([sum(map(len, want[:k])) for k in range(len(want))], want)]})
    cmp('时间钉：文字、绑的构想', {m['id']: [m['label'], m['drift_node_id'] if m['drift_node_id'] in ln else None] for m in marks}, {i: [p['label'], p['entry']] for i, p in pin.items() if i not in act_ids})
    cmp('时间钉的先后', {B: [m['id'] for m in sorted(marks, key=lambda m: (m['narrative_order'], m['id']))]}, {B: [m['id'] for m in sorted(marks, key=lambda m: (pin.get(m['id'], {'at': 1e18})['at'], m['id']))]})
    cmp('幕：名字、颜色、绑的构想（标尺钉）', {a['id']: [a['name'], a['color'] or None, a['drift_node_id'] if a['drift_node_id'] in ln else None] for a in acts}, {i: [p['label'], p['color'] or None, p['entry']] for i, p in pin.items() if i in act_ids})
    cmp('幕：书稿里同名的一层', {a['id']: a['name'] for a in acts}, {a['id']: E[a['id']]['title'] for a in acts if a['id'] in E})

    note = {m['id']: m for m in items}; ent = lambda k, i: i if k in ('node', 'element', 'storyline', 'element_category', 'category') or (k in ('library_item', 'material') and i in note and note[i]['kind'] == 'text') else None
    # 列表里只有两头都活着的条目，所以旧的一边也只留活着的
    alive = {i for i, e in E.items() if e['deleted_at'] is None}; types = {t['id']: t for t in w('entity_relation_type')}; ro, rn = {}, {}
    for r in w('entity_relation'):
        a, z = ent(r['from_kind'], r['from_id']), ent(r['to_kind'], r['to_id'])
        if a in alive and z in alive and a != z:
            t = types.get(r['relation_type_id']); sysk = t and t.get('system_key')
            sym = t and t.get('orientation') == 'symmetric'; name = ASSOC if sysk else t['name']
            ro[(name, *(sorted((a, z)) if sym or sysk else (a, z)))] = 1
    for t in N['rel']:
        for r in t['rows']:
            for a in r['left']:
                for z in r['right']: rn[(t['name'], *(sorted((a, z)) if t['direction'] == 'symmetric' or t['name'] == ASSOC else (a, z)))] = 1
    cmp('关系（逐对）', ro, rn)
    cmp('关系类型：名字、说明、有没有方向', {t['id']: [t['name'], t['description'] or '', t['orientation'] == 'symmetric'] for t in types.values() if not t.get('system_key')}, {t['id']: [t['name'], T(t['description']), t['direction'] == 'symmetric'] for t in N['rel'] if t['id'] in types})

    for i, g in grids.items():
        if i not in ln: continue
        G = N['g' + i.replace('-', '')]['grid']
        cmp('情节规划：行、列、格子', {i: [[r['label'] or '' for r in q('SELECT * FROM plot_grid_row WHERE document_id=? ORDER BY position_key,id', g['id'])], [r['label'] or '' for r in q('SELECT * FROM plot_grid_column WHERE document_id=? ORDER BY position_key,id', g['id'])],
             sorted([c['row_id'], c['column_id'], c['value']] for c in q('SELECT * FROM plot_grid_cell WHERE document_id=?', g['id']) if c['value'])]},
            {i: [[r['label'] for r in G['rows']], [r['label'] for r in G['columns']], sorted([c['row'], c['column'], c['text']] for c in G['cells'] if c['text'])]})

    C = {c['id']: c for c in N['comments']}; auto = lambda c: (J(c['metadata_json'], {}) or {}).get('kind') in ('todo-autoparse', 'note-task')
    cs = {'converted': 'resolved'}; mine = [c for c in w('comment') if not auto(c)]
    cmp('批注：文字、状态、署名', {c['id']: [plain(c['body_json']), cs.get(c['status'], c['status']), c['author_name']] for c in mine}, {c['id']: ['\n'.join(s for s in T(C[c['id']]['body']).replace('\u2028', '\n').split('\n') if s), C[c['id']]['status'], C[c['id']]['author_name']] for c in mine if c['id'] in C})
    cmp('从正文生成的待办：条数', {B: sum(1 for c in w('comment') if auto(c) and c['target_id'] in alive)}, {B: sum(1 for c in N['comments'] if c['projection'] and not c['unlocated'])})
    P = {p['id']: p for e in live(elements) for p in N['t' + e['id'].replace('-', '')]['patches']}; le = {e['id'] for e in live(elements)}
    cmp('补丁：标题、文字、出处', {p['id']: [p['title'] or '', plain(p['content_json']), p['source_block_text'] or '', p['source_node_id'], p['element_id']] for p in w('element_patch') if p['element_id'] in le},
        {i: [p['title'] or '', '\n'.join(s for s in p['body'].replace('\u2028', '\n').split('\n') if s), p['source_text'] or '', p['source_entry'], p['entry']] for i, p in P.items()})
    M = {m['id']: m for m in N['memory']}
    cmp('Project Memory：文字、种类、状态、是否已移除', {m['id']: [m['body'], m['kind'], m['status'], bool(m['deleted_at'])] for m in w('agent_memory')}, {i: [m['body'], m['kind'], m['status'], m['removed']] for i, m in M.items()})

    cmp('文本素材：标题', {m['id']: m['title'] for m in text_items}, {m['id']: E[m['id']]['title'] for m in text_items if m['id'] in E})
    fn = {f['id']: f['name'] for f in folders}; used = {m['folder_id'] for m in items if m['folder_id'] in fn and (m['kind'] == 'text' or m['asset_id'])}
    cmp('素材夹（直接放着东西的）', {f: fn[f] for f in used}, {f: (E[f]['title'] if f in E else next((x['name'] for x in N['folders'] if x['id'] == f), None)) for f in used})
    A = {a['id']: a for a in N['assets']}; first = {}
    for m in sorted((m for m in items if m['asset_id'] and m['title']), key=lambda m: (m['order_key'], m['id'])): first.setdefault(m['asset_id'], m['title'])
    cmp('文件：大小、哈希、尺寸', {a['id']: [a['source_size_bytes'], a['source_sha256'], a['width'], a['height']] for a in assets}, {i: [a['size'], a['sha256'], a['width'], a['height']] for i, a in A.items()})
    cmp('文件的名字（有标题的素材）', {i: t for i, t in first.items() if i in A}, {i: A[i]['name'] for i in first if i in A})
    disk = {p.parent.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in pathlib.Path(new_lib, 'assets', B).glob('*/source.*')}
    cmp('文件：新库磁盘上的字节', {a['id']: a['source_sha256'] for a in assets}, disk)

    json_of = {r['node_id']: r['content_json'] for r in q('SELECT c.* FROM node_content c JOIN book_node n ON n.id=c.node_id WHERE n.project_id=?', B)}; json_of.update({m['id']: m['body_json'] for m in text_items})
    po, pn = {}, {}
    for i in [n['id'] for n in live(nodes)] + [m['id'] for m in text_items]:
        x = N['p' + i.replace('-', '')]; assert x['total'] == len(x['paragraphs'])
        po[i], pn[i] = lines(J(json_of.get(i), {})), newlines(x['paragraphs'])
    cmp('正文（逐段文字；旧的一边取缓存，只对交接过的库可信）', po, pn)

    seen = {h: {p['id']: p['ts'] for p in N.get('h' + h.replace('-', ''), [])} for h in {x['entity_id'] for x in hist}}
    cmp('历史快照：一行一个点', {h['id']: 1 for h in hist if h['entity_id'] in owners and h['content_json']}, {p[len('import-v1:'):]: 1 for m in seen.values() for p in m if p.startswith('import-v1:')})
    if 'writing_day' in has:
        days = collections.Counter()
        for d in w('writing_day'): days[d['day']] += d['words']
        if days:
            last = max(days); got = ask([('d', 'book.writing_days', {**b, 'today': last, 'days': 400})])['d']['days']
            cmp('写作日（最近 400 天）', {k: v for k, v in days.items() if v}, {d['day']: d['words'] for d in got if d['words']})

bad = sum(len(v['diff']) for v in out.values())
for k, v in out.items(): print(f"{'一致' if not v['diff'] else '不同 ' + str(len(v['diff']))}\t{k}\t旧 {v['old']}\t新 {v['new']}")
if len(sys.argv) > 5: pathlib.Path(sys.argv[5]).write_text(json.dumps(out, ensure_ascii=False, indent=1))
sys.exit(1 if bad else 0)
