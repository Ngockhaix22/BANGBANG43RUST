import sys, os, json, struct
sys.dont_write_bytecode = True
sys.path.insert(0, r'D:\BANGBANG\server')
os.environ['BB_DATABASE'] = os.path.abspath('py_copy.sqlite3')
import random, battle_runtime
T = [0]
A=int(os.environ.get('BB_DIFF_A','10000001')); B=int(os.environ.get('BB_DIFF_B','10000001'))
state = {'battle': {'scene_id': 7}, 'room': {'map_id': 101, 'camp': 1}, 'char_id': 101, 'name': 'p101',
         'tank_id': A, 'tank_level': 5,
         'bot': {'acct_id': 102, 'name': 'p102', 'tank_id': B, 'tank_level': 5, 'in_room': True}}
arena = battle_runtime.BattleArena(state, clock=lambda: T[0], rng=random.Random(1), serial_start=0)
out = []
def rec(tag, packets):
    for p in packets:
        out.append([tag, p[0], bytes(p[1]).hex()])
script = json.load(open(sys.argv[1]))
for step in script:
    T[0] = step['t']
    if step['op'] == 'tick':
        rec(step['t'], arena.tick(step['t']))
    else:
        body = bytes.fromhex(step['payload'])
        actor = arena.player if step['op'] == 'in' else arena.actors[2]
        rec(step['t'], actor.handle(step['msg'], body))
json.dump({'packets': out, 'hp': [str(arena.actors[1].hp), str(arena.actors[2].hp)],
           'pos': [arena.actors[1].position_at(T[0]), arena.actors[2].position_at(T[0])]}, open(sys.argv[2], 'w'))
print(len(out), 'packets', [str(arena.actors[i].hp) for i in (1,2)])
