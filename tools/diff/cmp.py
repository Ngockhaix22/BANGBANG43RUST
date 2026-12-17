import json,sys
a=json.load(open('py_out.json'));b=json.load(open('rs_out.json'))
print('hp py',a['hp'],'rs',b['hp'])
pa,pb=a['packets'],b['packets']
print(len(pa),len(pb))
for i,(x,y) in enumerate(zip(pa,pb)):
    if x!=y:
        print('first diff at',i)
        for j in range(max(0,i-3),min(i+6,max(len(pa),len(pb)))):
            print(' py',pa[j] if j<len(pa) else None)
            print(' rs',pb[j] if j<len(pb) else None)
        break
else:
    print('identical prefix; lengths',len(pa),len(pb))
