"""Sinh web_override/html5/m81407_buff_icons.js: buff nao dung icon gi tren HUD.

Bang goc cua game de `offline_empty_buff.png` (anh trong 1x1) cho ~2700 buff, va nhieu ten icon
khac tro toi cung mot anh tim thay the. Voi moi buff nhu vay chon icon that co san trong rez/:
ky nang Guild cung id -> buff cung ten -> ky nang cung tank -> icon chung theo loai hieu ung.
Buff ky thuat (danh dau phan ung, doi skill...) tra ve null: khong chiem o tren thanh buff.
Chay: python tools/buff_icons/build_buff_icons.py   (chi doc D:/BANGBANG)
"""
import re,io,json,collections,os
D='D:/BANGBANG/'
def tab(n):
    s=io.open(D+f'data/xmlpack/{n}.xml',encoding='utf-8').read()
    return [dict(re.findall(r'<(\w+)>(.*?)</\1>',e,re.S)) for e in re.findall(r'<entry>(.*?)</entry>',s,re.S)]
f=io.open('D:/BANGBANG_RUST/data/fileList_unpacked.xml',encoding='utf-8',errors='ignore').read()
FL=dict(re.findall(r'<key>([^<]*)</key>\s*<value>([^<]*)</value>',f))
B={d['nBuffId']:d for d in tab('BuffTemplate_table')}
S={d['nId']:d for d in tab('SkillTemplate_table')}
E={d['nId']:d for d in tab('EffectTemplate_table')}
TX=json.load(io.open(D+'www/html5/m72_buff_texts.json',encoding='utf-8'))['localizedText']
def file(kind,name):
    p=f'zh_CN/icon/{kind}/{name}'
    for q in (FL.get(p),p):
        if q and os.path.exists(D+'www/rez/'+q): return '/rez/'+q
from PIL import Image
import functools,hashlib
PURPLE=hashlib.md5(open('D:/BANGBANG/www'+file('buff','buff_abao1.jpg'),'rb').read()).hexdigest()
@functools.lru_cache(None)
def big(u): 
    try:
        if hashlib.md5(open('D:/BANGBANG/www'+u,'rb').read()).hexdigest()==PURPLE: return False
        return Image.open('D:/BANGBANG/www'+u).size[0]>=16
    except Exception: return False
def icon(kind,n):
    u=n and file(kind,n); return u if u and big(u) else None
EMPTY='offline_empty_buff.png'
vn=lambda x:TX.get(x or '',x or '')
TECH=re.compile('表现|特效|判定|不可移除|不能移除|引爆|反应|触发|替换|切换|转换|变换|变为技能|删除|清除|移除|计时|倒计|客户端|位移|碰撞|给自己|自动|被击|施放|释放|BUFF|buff|隐藏技能|瞬发')
STATE={'201','30','27','29','21','54','2','28','60','33','36','66','26','32','35','31','24','1','74','61','41','22','62','67','44','75','25','58','56'}
def dur(d): return int(d.get('iPersistTime') or -1)
TECHD=re.compile('表现|判定|不可移除|不能移除|反应|替换|给自己|无法移除|空$')
def shown(d):
    n=d.get('szBuffName','').strip(); raw=d.get('szBuffDesc') or ''; desc=vn(raw).strip()
    if not n or n.isdigit() or TECH.search(n) or TECHD.search(raw): return False
    if 0<=dur(d)<=500: return False
    t=d.get('nEffectType')
    if t in STATE: return True
    if desc in ('','Không','None'): return False
    if t=='49': return dur(d)>=1500 or (dur(d)<0 and desc!=vn(n))
    return desc!=vn(n) and t in {'200','52','38','63'}
byname=collections.defaultdict(list)
for k,d in B.items():
    if d.get('szBuffIcon') not in (None,EMPTY) and icon('buff',d['szBuffIcon']): byname[d.get('szBuffName')].append(k)
bypref=collections.defaultdict(list)
for k,s in S.items():
    if icon('skills',s.get('szIconPath1')): bypref[k[:4] if len(k)==6 else k[:-2]].append(k)
sk_by_name=collections.defaultdict(list)
for k,s in S.items():
    if icon('skills',s.get('szIconPath1')): sk_by_name[s['szName']].append(k)
def pick(k):
    d=B[k]; n=d.get('szBuffName'); s=S.get(k)
    if s and 'skill_guide_' in s.get('szIconPath1',''):
        for u in (icon('buff',s['szIconPath1'].replace('skill_guide','buff_guide')),icon('skills',s['szIconPath1'])):
            if u: return u,'guild'
    sib=[x for x in byname.get(n,()) if x[:3]==k[:3] and len(x)==len(k)] or (byname.get(n) if len(k)!=6 else None)
    if sib: return icon('buff',B[sib[0]]['szBuffIcon']),'ten'
    if len(k)==6:
        own=[x for x in sk_by_name.get(n,()) if x[:3]==k[:3]]
        if own: return icon('skills',S[own[0]]['szIconPath1']),'skill-ten'
        p=bypref.get(k[:4])
        if p: return icon('skills',S[sorted(p)[0]]['szIconPath1']),'skill'
    if sk_by_name.get(n): return icon('skills',S[sk_by_name[n][0]]['szIconPath1']),'skill-ten2'
    return generic(d),'chung'
def generic(d):
    t,p,v=d.get('nEffectType'),d.get('nTypeParam'),float(d.get('fEffectValA') or 0)
    f=None
    low=t=='201' and v<0 and p in('4','5','6','7','8','9','10')
    hurt=re.search('减少|降低|失去|损失|扣|伤害|燃烧|灼烧|毒|流血|掉血',(d.get('szBuffDesc')or'')+d.get('szBuffName',''))
    if t in('201','200'):
        f={'4':'buff_guide_bd_wg.jpg','5':'skill_guide_bd_ng.jpg','6':'skill_guide_bd_wj.jpg','7':'skill_guide_bd_nd.jpg','2':'skill_guide_bd_wj.jpg','8':'buff_guide_bd_wc.jpg','9':'skill_guide_bd_nc.jpg','10':'buff_guide_bd_ss.jpg','12':'buff_guide_bd_sm.jpg','13':'buff_guide_bd_sm.jpg','21':'buff_guide_bd_sm.jpg','1':'buff_damage.jpg'}.get(p)
        if p=='11': f='buff_jiasu.jpg' if v>=0 else 'buff_slow.jpg'
    if low: f='buff_guide_zd_08.jpg'
    f=f or {'30':'buff_xuanyun.jpg','28':'buff_shield.jpg','29':'buff_hudun.jpg','21':'buff_hudun.jpg','54':'buff_hudun.jpg','27':'buff_du.jpg' if v<0 or hurt else 'buff_guide_bd_sm.jpg','60':'buff_du.jpg','26':'buff_qianxing.jpg','36':'buff_xuanyun.jpg','66':'buff_fajiazhao.jpg','35':'buff_fajiazhao.jpg'}.get(t,'buff_damage.jpg')
    return icon('skills' if f.startswith('skill') else 'buff',f)

def main():
    icons,index,fixed,plain,hidden=[],{},{},{},[]
    for k,d in B.items():
        name=d.get('szBuffIcon')
        if not name: continue
        own=None if name==EMPTY else icon('buff',name)
        if own: u,to=own,plain
        elif name==EMPTY and not shown(d): hidden.append(int(k)); continue
        else: u,to=pick(k)[0],fixed
        assert u,k
        u=u[len('/rez/zh_CN/icon/'):]
        to[int(k)]=index.setdefault(u,len(index))
        if len(icons)<len(index): icons.append(u)
    pack=lambda m:' '.join(f'{k}:{v}' for k,v in sorted(m.items()))
    js=io.open('D:/BANGBANG_RUST/tools/buff_icons/template.js',encoding='utf-8').read()
    js=js.replace('__DEFAULT__',str(index[icon('buff','buff_damage.jpg')[len('/rez/zh_CN/icon/'):]]))
    js=(js.replace('__ICONS__',' '.join(icons)).replace('__FIXED__',pack(fixed))
        .replace('__PLAIN__',pack(plain)).replace('__HIDDEN__',' '.join(map(str,sorted(hidden)))))
    io.open('D:/BANGBANG_RUST/web_override/html5/m81407_buff_icons.js','w',encoding='utf-8',newline='\n').write(js)
    print('icon',len(icons),'thay',len(fixed),'goc',len(plain),'an',len(hidden),'bytes',len(js))
if __name__=='__main__': main()
