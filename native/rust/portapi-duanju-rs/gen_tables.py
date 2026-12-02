#!/usr/bin/env python3
# 从 provider/specs.go 机械生成 Rust 规格/主机表（第 32 单元 gen_registry.py 同法）。
# 按 sourceEntries 的顶层块切分，块内各自提取 spec/aliases/hosts，避免跨条目误配。
import re, sys
from pathlib import Path

# 仓库根目录以脚本位置推导（native/rust/portapi-duanju-rs/gen_tables.py）。
root = Path(__file__).resolve().parents[3]
spec_src = (root / 'native/provider/specs.go').read_text()
prov_src = (root / 'native/provider/provider.go').read_text()

consts = dict(re.findall(r'(Source\w+)\s*=\s*"([^"]+)"', spec_src))
consts.update(re.findall(r'(Category\w+)\s+Category\s*=\s*"([^"]+)"', prov_src))
consts.update(re.findall(r'(Family\w+)\s+Family\s*=\s*"([^"]+)"', prov_src))

def gostr(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"') + '"'

# sourceEntries 的每个顶层块：以行首 "\t{" 开始，行首 "\t}," 结束
entries_src = spec_src[spec_src.index('var sourceEntries'):]
blocks = re.findall(r'\n\t\{\n(.*?)\n\t\},', entries_src, re.S)
print(f'{len(blocks)} blocks', file=sys.stderr)

entries = []
for block in blocks:
    sm = re.search(r'spec:\s*Spec\{(.*?)\}', block, re.S)
    am = re.search(r'aliases:\s*\[\]string\{(.*?)\}', block, re.S)
    hm = re.search(r'hosts:\s*\[\]string\{(.*?)\}', block, re.S)
    if not sm:
        print('WARN no spec in block', file=sys.stderr)
        continue
    body = sm.group(1)
    entry = {
        'aliases': re.findall(r'"([^"]*)"', am.group(1)) if am else [],
        'hosts': re.findall(r'"([^"]*)"', hm.group(1)) if hm else [],
    }
    for key in ('ID', 'Name', 'Base', 'Kind', 'Category', 'Family'):
        fm = re.search(key + r':\s*(\w+|"([^"]*)")', body)
        if fm:
            entry[key] = fm.group(2) if fm.group(2) is not None else consts.get(fm.group(1), fm.group(1))
        else:
            entry[key] = ''
    for key in ('Searcher', 'Paged', 'Browser'):
        entry[key] = bool(re.search(key + r':\s*true', body))
    if any(v == '' for v in (entry['ID'], entry['Category'], entry['Family'])):
        print('WARN incomplete entry', entry['ID'], file=sys.stderr)
    entries.append(entry)

print(f'parsed {len(entries)} entries', file=sys.stderr)

out = []
out.append('// 由 provider/specs.go sourceEntries 机械生成（gen_tables.py），勿手改。')
out.append('/// 规格 43 条（huangdou / dongpiandi 不在 sourceEntries，SpecOf 不命中）。')
out.append('pub struct SpecRow {')
out.append("    pub id: &'static str,")
out.append("    pub name: &'static str,")
out.append("    pub base: &'static str,")
out.append("    pub kind: &'static str,")
out.append("    pub category: &'static str,")
out.append("    pub family: &'static str,")
out.append('    pub searcher: bool,')
out.append('    pub paged: bool,')
out.append('    pub browser: bool,')
out.append('}')
out.append('')
out.append('pub static SPECS: &[SpecRow] = &[')
for e in entries:
    out.append('    SpecRow { id: %s, name: %s, base: %s, kind: %s, category: %s, family: %s, searcher: %s, paged: %s, browser: %s },' % (
        gostr(e['ID']), gostr(e['Name']), gostr(e['Base']), gostr(e['Kind']), gostr(e['Category']), gostr(e['Family']),
        'true' if e['Searcher'] else 'false', 'true' if e['Paged'] else 'false',
        'true' if e['Browser'] else 'false'))
out.append('];')
out.append('')
out.append('/// hostIndex：精确主机 → id（init 声明序，后覆盖前）。')
out.append('pub static HOST_INDEX: &[(&str, &str)] = &[')
seen = set()
for e in entries:
    for h in e['hosts']:
        if h.startswith('.'):
            continue
        if h in seen:
            print(f'WARN dup host {h}', file=sys.stderr)
        seen.add(h)
        out.append(f'    ({gostr(h)}, {gostr(e["ID"])}),')
out.append('];')
out.append('')
out.append('/// suffixHosts：点前缀后缀主机（init 声明序，首个命中生效）。')
out.append('pub static SUFFIX_HOSTS: &[(&str, &str)] = &[')
for e in entries:
    for h in e['hosts']:
        if h.startswith('.'):
            out.append(f'    ({gostr(e["ID"])}, {gostr(h)}),')
out.append('];')

open('tables/spec_table.rs', 'w').write('\n'.join(out) + '\n')
print('written tables/spec_table.rs', file=sys.stderr)
