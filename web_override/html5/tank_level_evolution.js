import {KURAMA,foxName} from './kurama/skin.js';
// Automatic tank visual evolution by level (Lv.1-3 Base -> Lv.4 Tier II -> Lv.5-6 Tier III).
// Every external ID below is verified present in both `hud.portraits` (Garage) and `m6.appearances` (Battle).
export const TANK_LEVEL_EVOLUTION = Object.freeze({
  10000001: Object.freeze({ base: 123, 4: 124, 5: 125, 6: 125, n2: "Iron Man 2", n3: "Iron Man 3" }),
  10000002: Object.freeze({ base: 833, 4: 834, 5: 835, 6: 835, n2: "Groot II", n3: "Groot III" }),
  10000003: Object.freeze({ base: 113, 4: 114, 5: 115, 6: 115, n2: "Panda 2", n3: "Panda 3" }),
  10000008: Object.freeze({ base: 143, 4: 144, 5: 145, 6: 145, n2: "Spider Man 2", n3: "Spider Man 3" }),
  10000019: Object.freeze({ base: 103, 4: 104, 5: 105, 6: 105, n2: "Gundam II", n3: "Gundam 3" }),
  10000029: Object.freeze({ base: 133, 4: 134, 5: 135, 6: 135, n2: "Chopper 2", n3: "Chopper 3" }),
  10000030: Object.freeze({ base: 153, 4: 154, 5: 155, 6: 155, n2: "Dark Knight 2", n3: "Dark Knight 3" }),
  10000031: Object.freeze({ base: 173, 4: 174, 5: 0, 6: 174, n2: "Captain II", n3: "" }),
  10000033: Object.freeze({ base: 183, 4: 184, 5: 185, 6: 185, n2: "Pea Shooter 2", n3: "Pea Shooter 3" }),
  10000034: Object.freeze({ base: 193, 4: 194, 5: 195, 6: 195, n2: "Hulk 2", n3: "Hulk 3" }),
  10000035: Object.freeze({ base: 203, 4: 204, 5: 205, 6: 205, n2: "Pegasus 2", n3: "Pegasus 3" }),
  10000036: Object.freeze({ base: 213, 4: 0, 5: 215, 6: 215, n2: "", n3: "Ngộ Không 3" }),
  10000037: Object.freeze({ base: 223, 4: 224, 5: 225, 6: 225, n2: "Hồ Lô 2", n3: "Hồ Lô 3" }),
  10000038: Object.freeze({ base: 233, 4: 234, 5: 0, 6: 234, n2: "Ghost Rider II", n3: "" }),
  10000039: Object.freeze({ base: 253, 4: 254, 5: 255, 6: 255, n2: "Thor 2", n3: "Thor 3" }),
  10000040: Object.freeze({ base: 243, 4: 244, 5: 245, 6: 245, n2: "Người Sói 2", n3: "Người Sói 3" }),
  10000041: Object.freeze({ base: 263, 4: 264, 5: 265, 6: 265, n2: "Legolas 2", n3: "Legolas 3" }),
  10000042: Object.freeze({ base: 273, 4: 274, 5: 275, 6: 275, n2: "Songoku 2", n3: "Songoku 3" }),
  10000043: Object.freeze({ base: 283, 4: 284, 5: 285, 6: 285, n2: "Thánh Gióng 2", n3: "Thánh Gióng 3" }),
  10000044: Object.freeze({ base: 293, 4: 294, 5: 295, 6: 295, n2: "Naruto 2", n3: "Naruto 3" }),
  10000046: Object.freeze({ base: 313, 4: 314, 5: 0, 6: 314, n2: "Luffy 2", n3: "" }),
  10000047: Object.freeze({ base: 323, 4: 324, 5: 325, 6: 325, n2: "Pikachu 2", n3: "Pikachu 3" }),
  10000048: Object.freeze({ base: 333, 4: 334, 5: 335, 6: 335, n2: "Sát Thủ 2", n3: "Sát Thủ 3" }),
  10000049: Object.freeze({ base: 343, 4: 344, 5: 345, 6: 345, n2: "Transformer 2", n3: "Transformer 3" }),
  10000050: Object.freeze({ base: 353, 4: 354, 5: 355, 6: 355, n2: "Thợ Săn Thời Gian 2", n3: "Thợ Săn Thời Gian 3" }),
  10000051: Object.freeze({ base: 363, 4: 364, 5: 365, 6: 365, n2: "Sơn Tinh 2", n3: "Sơn Tinh 3" }),
  10000052: Object.freeze({ base: 10501, 4: 0, 5: 10702, 6: 10702, n2: "", n3: "Xe Bí Ngô III" }),
  10000054: Object.freeze({ base: 10502, 4: 10511, 5: 10512, 6: 10512, n2: "Ông Già Noel II", n3: "Ông Già Noel III" }),
  10000055: Object.freeze({ base: 383, 4: 384, 5: 385, 6: 385, n2: "Kakashi 2", n3: "Kakashi 3" }),
  10000056: Object.freeze({ base: 393, 4: 394, 5: 395, 6: 395, n2: "Quan Công 2", n3: "Quan Công 3" }),
  10000057: Object.freeze({ base: 403, 4: 404, 5: 405, 6: 405, n2: "Dracula 2", n3: "Dracula 3" }),
  10000059: Object.freeze({ base: 423, 4: 424, 5: 425, 6: 425, n2: "Phượng Hoàng Lửa 2", n3: "Phượng Hoàng Lửa 3" }),
  10000060: Object.freeze({ base: 10711, 4: 0, 5: 10712, 6: 10712, n2: "", n3: "Minion 3" }),
  10000061: Object.freeze({ base: 431, 4: 435, 5: 436, 6: 436, n2: "Thiên Thần II", n3: "Thiên Thần III" }),
  10000062: Object.freeze({ base: 441, 4: 442, 5: 443, 6: 443, n2: "Optimus Prime 2", n3: "Optimus Prime 3" }),
  10000063: Object.freeze({ base: 453, 4: 454, 5: 455, 6: 455, n2: "Thạch Sanh 2", n3: "Thạch Sanh 3" }),
  10000064: Object.freeze({ base: 463, 4: 464, 5: 465, 6: 465, n2: "Ichigo II", n3: "Ichigo III" }),
  10000065: Object.freeze({ base: 473, 4: 474, 5: 475, 6: 475, n2: "Tiên Cá II", n3: "Tiên Cá III" }),
  10000066: Object.freeze({ base: 493, 4: 494, 5: 495, 6: 495, n2: "Edwina Knight II", n3: "Edwina Knight III" }),
  10000067: Object.freeze({ base: 503, 4: 504, 5: 505, 6: 505, n2: "Triệu Vân II", n3: "Triệu Vân III" }),
  10000069: Object.freeze({ base: 513, 4: 514, 5: 515, 6: 515, n2: "Bọ Cạp II", n3: "Bò Cạp III" }),
  10000070: Object.freeze({ base: 523, 4: 524, 5: 525, 6: 525, n2: "Deadpool II", n3: "Deadpool III" }),
  10000071: Object.freeze({ base: 533, 4: 534, 5: 535, 6: 535, n2: "Joker II", n3: "Joker III" }),
  10000072: Object.freeze({ base: 543, 4: 544, 5: 545, 6: 545, n2: "Apocalypse II", n3: "Apocalypse III" }),
  10000074: Object.freeze({ base: 563, 4: 564, 5: 565, 6: 565, n2: "Điêu Thuyền II", n3: "Điêu Thuyền III" }),
  10000075: Object.freeze({ base: 573, 4: 574, 5: 575, 6: 575, n2: "Lữ Bố II", n3: "Lữ Bố III" }),
  10000076: Object.freeze({ base: 583, 4: 584, 5: 585, 6: 585, n2: "Kaneki - Ghoul II", n3: "Kaneki - Ghoul III" }),
  10000077: Object.freeze({ base: 593, 4: 594, 5: 595, 6: 595, n2: "Zoro II", n3: "Zoro III" }),
  10000078: Object.freeze({ base: 603, 4: 604, 5: 605, 6: 605, n2: "Mikasa II", n3: "Mikasa III" }),
  10000079: Object.freeze({ base: 613, 4: 614, 5: 615, 6: 615, n2: "Thủy Tinh II", n3: "Thủy Tinh III" }),
  10000080: Object.freeze({ base: 623, 4: 624, 5: 625, 6: 625, n2: "Doraemon II", n3: "Doraemon III" }),
  10000081: Object.freeze({ base: 633, 4: 634, 5: 635, 6: 635, n2: "Kiếm Thần II", n3: "Kiếm Thần III" }),
  10000082: Object.freeze({ base: 642, 4: 0, 5: 643, 6: 643, n2: "", n3: "Na Tra III" }),
  10000083: Object.freeze({ base: 651, 4: 652, 5: 653, 6: 653, n2: "Doctor Strange II", n3: "Doctor Strange III" }),
  10000084: Object.freeze({ base: 662, 4: 0, 5: 663, 6: 663, n2: "", n3: "Gia Cát Lượng III" }),
  10000086: Object.freeze({ base: 681, 4: 682, 5: 683, 6: 683, n2: "Cửu Vĩ Hồ II", n3: "Cửu Vĩ Hồ III" }),
  10000087: Object.freeze({ base: 691, 4: 692, 5: 693, 6: 693, n2: "Dương Tiễn II", n3: "Dương Tiễn III" }),
  10000090: Object.freeze({ base: 722, 4: 0, 5: 723, 6: 723, n2: "", n3: "Natsu III" }),
  10000091: Object.freeze({ base: 731, 4: 732, 5: 733, 6: 733, n2: "Tào Tháo II", n3: "Tào Tháo III" }),
  10000092: Object.freeze({ base: 741, 4: 742, 5: 743, 6: 743, n2: "Hades II", n3: "Hades III" }),
  10000093: Object.freeze({ base: 751, 4: 752, 5: 0, 6: 752, n2: "Sasuke II", n3: "" }),
  10000094: Object.freeze({ base: 761, 4: 762, 5: 763, 6: 763, n2: "Lạc Long Quân II", n3: "Lạc Long Quân III" }),
  10000095: Object.freeze({ base: 771, 4: 772, 5: 773, 6: 773, n2: "Kurumi II", n3: "Kurumi III" }),
  10000096: Object.freeze({ base: 782, 4: 0, 5: 783, 6: 783, n2: "", n3: "Kirito III" }),
  10000097: Object.freeze({ base: 791, 4: 792, 5: 793, 6: 793, n2: "Magneto 2", n3: "Magneto 3" }),
  10000098: Object.freeze({ base: 868, 4: 0, 5: 869, 6: 869, n2: "", n3: "Tư Mã Ý III" }),
  10000099: Object.freeze({ base: 811, 4: 812, 5: 813, 6: 813, n2: "Hoa Mộc Lan II", n3: "Hoa Mộc Lan III" }),
  10000100: Object.freeze({ base: 814, 4: 815, 5: 816, 6: 816, n2: "Black Panther II", n3: "Black Panther III" }),
  10000101: Object.freeze({ base: 817, 4: 818, 5: 819, 6: 819, n2: "Sniper II", n3: "Sniper III" }),
  10000102: Object.freeze({ base: 820, 4: 821, 5: 822, 6: 822, n2: "Saitama II", n3: "Saitama III" }),
  10000103: Object.freeze({ base: 824, 4: 0, 5: 825, 6: 825, n2: "", n3: "Ngưu Ma Vương III" }),
  10000104: Object.freeze({ base: 826, 4: 827, 5: 828, 6: 828, n2: "Falcon II", n3: "Falcon III" }),
  10000105: Object.freeze({ base: 871, 4: 0, 5: 872, 6: 872, n2: "", n3: "Hỏa Thần III" }),
  10000106: Object.freeze({ base: 861, 4: 862, 5: 863, 6: 863, n2: "Elsa II", n3: "Elsa III" }),
  10000107: Object.freeze({ base: 865, 4: 0, 5: 866, 6: 866, n2: "", n3: "Hikari III" }),
  10000108: Object.freeze({ base: 877, 4: 878, 5: 879, 6: 879, n2: "Shadowblade II", n3: "Shadowblade III" }),
  10000109: Object.freeze({ base: 881, 4: 0, 5: 882, 6: 882, n2: "", n3: "Thạch Thần 3" }),
  10000110: Object.freeze({ base: 883, 4: 884, 5: 885, 6: 885, n2: "Aquaman II", n3: "Aquaman III" }),
  10000111: Object.freeze({ base: 887, 4: 0, 5: 888, 6: 888, n2: "", n3: "Tsubasa III" }),
  10000112: Object.freeze({ base: 889, 4: 890, 5: 891, 6: 891, n2: "Chu Du II", n3: "Chu Du III" }),
  10000113: Object.freeze({ base: 892, 4: 893, 5: 894, 6: 894, n2: "Nữ Thần Thời Gian II", n3: "Nữ Thần Thời Gian III" }),
  10000114: Object.freeze({ base: 895, 4: 896, 5: 897, 6: 897, n2: "Night Wing II", n3: "Night Wing III" }),
  10000115: Object.freeze({ base: 898, 4: 899, 5: 900, 6: 900, n2: "Daredevil II", n3: "Daredevil III" }),
  10000116: Object.freeze({ base: 920, 4: 0, 5: 0, 6: 0, n2: "", n3: "" }),
  10000118: Object.freeze({ base: 924, 4: 0, 5: 0, 6: 0, n2: "", n3: "" }),
  10000119: Object.freeze({ base: 925, 4: 0, 5: 0, 6: 0, n2: "", n3: "" }),
  10000120: Object.freeze({ base: 926, 4: 0, 5: 0, 6: 0, n2: "", n3: "" }),
  10000121: Object.freeze({ base: 927, 4: 0, 5: 0, 6: 0, n2: "", n3: "" }),
});

// Legacy/broken external IDs missing from HUD/battle catalogs, remapped to their verified visible sprite.
export const BROKEN_EXTERNAL_REMAP = Object.freeze({
  452: 453,
  483: 833,
  641: 642,
  661: 662,
  721: 722,
  781: 782,
  823: 824,
  864: 865,
  867: 868,
  870: 871,
  880: 881,
  886: 887,
  10504: 10711,
  10648: 603,
});

export function sanitizeTankExternalId(tankId, externalId) {
  const ext = Number(externalId) || 0;
  if (!ext) return 0;
  if (ext === 10701) {
    if (Number(tankId) === 10000074) return 3007415; // Fire Dance (Điêu Thuyền)
    if (Number(tankId) === 10000052) return 10501;   // Bí Ngô Vương fallback
  }
  return BROKEN_EXTERNAL_REMAP[ext] || ext;
}

export function tankEvolutionRule(tankId) {
  return TANK_LEVEL_EVOLUTION[Number(tankId)] || null;
}

export function tankEvolutionExternalForLevel(tankId, level = 1) {
  const rule = tankEvolutionRule(tankId);
  if (!rule) return 0;
  const lv = Math.max(1, Number(level) || 1);
  if (lv >= 5 && rule[5]) return rule[5];
  if (lv >= 4 && rule[4]) return rule[4];
  return rule.base || 0;
}

export function tankEvolutionUnlockedAtLevel(tankId, oldLevel, newLevel) {
  const oldExt = tankEvolutionExternalForLevel(tankId, oldLevel);
  const newExt = tankEvolutionExternalForLevel(tankId, newLevel);
  if (!newExt || newExt === oldExt) return null;
  const rule = tankEvolutionRule(tankId);
  const tier = Number(newLevel) >= 5 && rule?.[5] === newExt ? 3 : 2;
  const label = tier === 3 ? (rule?.n3 || "Bậc III") : (rule?.n2 || "Bậc II");
  return { oldExternalId: oldExt, newExternalId: newExt, tier, label };
}

/** Resolve visual external ID: explicit non-zero external wins (after sanitizing broken IDs); 0 auto-evolves by level. */
export function resolveTankVisualExternal(tank, nativeExternal = tank?.externalId ?? 0) {
  const raw = Number(nativeExternal) || 0;
  const ext = sanitizeTankExternalId(tank?.tankId, raw);
  if (ext > 0) return ext;
  const level = Number(tank?.tankLevel ?? tank?.level ?? 1) || 1;
  const evolved = tankEvolutionExternalForLevel(tank?.tankId, level);
  return evolved > 0 ? evolved : ext;
}

/** Build free level-evolution choices for the SKIN gallery (deduplicated by externalId so cards never collide). */
export function tankLevelLookChoices(tank, baseName = "", ownedByExternal = null) {
  const rule = tankEvolutionRule(tank?.tankId);
  if (!rule) return [];
  const level = Number(tank?.tankLevel ?? tank?.level ?? 1) || 1;
  const current = resolveTankVisualExternal(tank, tank?.externalId ?? 0);
  const tiers = [];
  const seen = new Set();
  const pushTier = (externalId, requiredLevel, displayName, quality) => {
    const ext = Number(externalId) || 0;
    if (!ext || seen.has(ext)) return;
    seen.add(ext);
    tiers.push([ext, requiredLevel, displayName, quality]);
  };
  pushTier(rule.base, 1, baseName || "Gốc", 0);
  if (rule[4]) pushTier(rule[4], 4, rule.n2 || `${baseName} 2`, 2);
  if (rule[5]) pushTier(rule[5], 5, rule.n3 || `${baseName} 3`, 3);
  return tiers.map(([externalId, requiredLevel, displayName, quality]) => {
    const unlockedByLevel = Number.isInteger(level) && level >= requiredLevel;
    const ownedItem = ownedByExternal?.get?.(externalId) || null;
    const owned = unlockedByLevel || Boolean(ownedItem);
    const useLevelToken = unlockedByLevel;
    return {
      itemId: ownedItem ? Number(ownedItem.templateId || 0) : 0,
      itemUuid: ownedItem?.uuid || "",
      equipmentToken: useLevelToken ? `level-look:${externalId}` : (ownedItem?.uuid || ""),
      levelLook: true,
      externalId,
      requiredLevel,
      quality,
      owned,
      ready: true,
      usable: owned && (useLevelToken || Number(ownedItem?.lifeTime || 0) === 0),
      lifeTime: useLevelToken ? 0 : Number(ownedItem?.lifeTime || 0),
      active: current === externalId,
      name: displayName,
      reason: `Mở miễn phí ở cấp tank ${requiredLevel}.`,
    };
  });
}
