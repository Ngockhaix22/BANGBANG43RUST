"""Ranked bot equipment dump from the read-only Python server implementation."""
import json
import os
import sys

os.environ['BB_DATABASE'] = os.path.abspath('py_copy.sqlite3')
sys.path.insert(0, r'D:\BANGBANG\server')
import bot_loadouts

tanks = [int(v) for v in os.environ['BB_BOT_TANKS'].split(',') if v]
result = {}
for tank in tanks:
    for rating in (1000, 1300, 1600):
        bot = {'tank_id': tank, 'elo': rating}
        bot_loadouts.apply(bot, {'ranked': True})
        result[f'{tank}:{rating}'] = {
            'tank': tank,
            'rating': rating,
            'role': bot.get('bot_loadout_role'),
            'guild': bot.get('guild'),
            'crystals': bot.get('crystals', []),
            'military': bot.get('military'),
            'military_star': bot.get('military_star'),
            'full': bool(bot.get('bot_rank_full')),
        }
with open('py_out.json', 'w', encoding='utf-8') as f:
    json.dump(result, f, ensure_ascii=False, sort_keys=True)
print(f'{len(result)} ranked loadout cases')
