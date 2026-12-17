import sys, json, sqlite3, importlib
sys.dont_write_bytecode = True
sys.path.insert(0, r'D:\BANGBANG\server')
c = sqlite3.connect('file:D:/BANGBANG_RUST/data/bangbang_test.sqlite3?mode=ro', uri=True)
c.row_factory = sqlite3.Row
out = {}
for fname in ('TankUpTemplate_table.xml','TankBaseTemplate_table.xml','ItemTemplate_table.xml','SkillTemplate_table.xml','BuffTemplate_table.xml','TankStrengthenTemplate_table.xml','EffectTemplate_table.xml','NpcTemplate_table.xml','BulletExhibit_table.xml'):
    table=c.execute('select sql_table from template_sources where filename=?',(fname,)).fetchone()[0]
    rows = [ {k: r[k] for k in r.keys() if k != '_ordinal'} for r in c.execute(f'SELECT * FROM "{table}"')]
    base_keys = {json.dumps(r, sort_keys=True) for r in rows}
    for mod in ('batgioi_data','dragonlancer_data','longvuong_data','xichloi_data','madara_data','hacbach_data'):
        m = importlib.import_module(mod)
        rows = list(m.merge_rows(fname, rows))
    added = [r for r in rows if json.dumps(r, sort_keys=True, default=str) not in base_keys]
    out[fname] = [{k: (None if v is None else str(v)) for k, v in r.items()} for r in added]
json.dump(out, open(r'D:\BANGBANG_RUST\fixtures\bangbang_ref\data\sidecar_template_rows.json','w',encoding='utf-8'), ensure_ascii=False)
print({k: len(v) for k, v in out.items()})
