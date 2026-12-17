"""Single-player PvE packet differential driver; run via run_pve_diff.sh."""
import json, os, random, sys

sys.dont_write_bytecode = True
sys.path.insert(0, r'D:\BANGBANG\server')
os.environ['BB_DATABASE'] = os.path.abspath('py_copy.sqlite3')

import battle_runtime, battle_entry, battle_persistence

battle_entry.time.time = lambda: 1700000000
MAP = int(os.environ.get('BB_PVE_MAP', '201'))
TANK = int(os.environ.get('BB_PVE_TANK', '10000001'))
END = int(os.environ.get('BB_PVE_END', '60000'))
SEED = int(os.environ.get('BB_PVE_SEED', '7'))
T = [0]
state = {
    'battle': {'scene_id': 7},
    'room': {'map_id': MAP, 'camp': 1, 'room_type': 4},
    'char_id': 101, 'name': 'p101', 'tank_id': TANK, 'tank_level': 5,
}
arena = battle_runtime.BattleArena(
    state, clock=lambda: T[0], rng=random.Random(SEED), bot_attacks=False, serial_start=0
)
packets = []
t = 0
while t <= END:
    T[0] = t
    for mid, body in arena.tick(t):
        packets.append([t, mid, bytes(body).hex()])
    if t in (1000, END):
        for mid, body in battle_entry.entry_packets(arena.state, arena, arena.player) + battle_persistence.resume_packets(arena, arena.player):
            packets.append([-1, mid, bytes(body).hex()])
    t += 50

actors = [
    {'id': int(ident), 'hp': str(actor.hp), 'pos': list(actor.position_at(T[0]))}
    for ident, actor in sorted(arena.actors.items())
]
json.dump({'packets': packets, 'actors': actors}, open(sys.argv[1], 'w'))
print(len(packets), 'packets', len(actors), 'actors')
