# Bot AI + map objects/modes differential harness (Python side): full BattleArena PK init.
import sys, os, json
sys.dont_write_bytecode = True
sys.path.insert(0, r'D:\BANGBANG\server')
os.environ['BB_DATABASE'] = os.path.abspath('py_copy.sqlite3')
import random, map_objects, battle_runtime, battle_entry, battle_persistence
battle_entry.time.time = lambda: 1700000000  # S1586 epoch is wall time; pin it for the diff
MAP = int(os.environ.get('BB_BOT_MAP', '4'))
TANKS = [int(x) for x in os.environ.get('BB_BOT_TANK', '10000001').split(',')]
TANKS = (TANKS * 4)[:4]
END = int(os.environ.get('BB_BOT_END', '60000'))
SEED = int(os.environ.get('BB_BOT_SEED', '7'))
T = [0]
bots = [dict(object_id=i, acct_id=100 + i, name='b%d' % i, tank_id=TANKS[i - 1], tank_level=5, side=side, in_room=True)
        for i, side in ((2, 'allies'), (3, 'enemies'), (4, 'enemies'))]
state = {'battle': {'scene_id': 7}, 'room': {'map_id': MAP, 'camp': 1, 'room_type': 2},
         'char_id': 101, 'name': 'p101', 'tank_id': TANKS[0], 'tank_level': 5, 'bots': bots}
arena = battle_runtime.BattleArena(state, clock=lambda: T[0], rng=random.Random(SEED), bot_attacks=True, serial_start=0)
DBG = [int(x) for x in os.environ['BB_BOT_DEBUG'].split(':')] if os.environ.get('BB_BOT_DEBUG') else None
dbg = []
out = []
t = 0
while t <= END:
    T[0] = t
    for p in arena.tick(t):
        out.append([t, p[0], bytes(p[1]).hex()])
    if DBG and DBG[1] <= t <= DBG[2]:
        b = arena.bot_brains.get(DBG[0], {})
        a = arena.actors[DBG[0]]
        dbg.append([t, [round(v, 3) for v in a.position_at(t)], b.get('goal'), [list(p) for p in b.get('path', [])][:4],
                    b.get('repath_at'), b.get('target'), b.get('notice_at'), bool(b.get('route_blocker')),
                    [[o['id'], [round(v, 3) for v in o['pos']], o.get('barrier', False)] for o in b.get('observations', [])]])
    if t in (1000, END):
        for viewer in (1,):
            actor = arena.actors[viewer]
            for p in battle_entry.entry_packets(arena.state, arena, actor) + battle_persistence.resume_packets(arena, actor):
                out.append([-viewer, p[0], bytes(p[1]).hex()])
    t += 50
ids = sorted(arena.actors)
if DBG: json.dump(dbg, open('py_dbg.json', 'w'))
json.dump({'packets': out, 'hp': [str(arena.actors[i].hp) for i in ids],
           'pos': [list(arena.actors[i].position_at(T[0])) for i in ids]}, open(sys.argv[1], 'w'))
print(len(out), 'packets', [str(arena.actors[i].hp) for i in ids])
