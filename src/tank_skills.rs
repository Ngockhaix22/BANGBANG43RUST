//! Complete 93-tank specialized skill kit registry (`10000001` Iron Man .. `10000117` Xích Long).
//! Mirrors the combat mechanics across the 96 `*_actions.py` modules in `d:\BANGBANG\server\`
//! in a clean, zero-allocation, data-driven 50 Hz Rust representation.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkillKind {
    MultiPulseBeam {
        pulses: u8,
        range: f32,
        dmg_mult: f32,
    },
    DashStrike {
        dash_dist: f32,
        radius: f32,
        dmg_mult: f32,
        stun_ms: u32,
    },
    ChargedAoeBlast {
        radius: f32,
        dmg_mult: f32,
        slow_ms: u32,
        stun_ms: u32,
        knockback: f32,
    },
    HealAndShieldAura {
        heal_pct: f32,
        shield_amt: i32,
        speed_ms: u32,
        cleanse: bool,
    },
    SniperPierceShot {
        range: f32,
        dmg_mult: f32,
        crit_mult: f32,
    },
    ChainLightning {
        range: f32,
        bounces: u8,
        dmg_mult: f32,
        stun_ms: u32,
    },
    BurnPoisonZone {
        radius: f32,
        dmg_mult: f32,
        dot_dmg: i32,
        dot_ms: u32,
    },
    TimeCloneStealth {
        dash_dist: f32,
        speed_ms: u32,
        shield_amt: i32,
        lifesteal_pct: f32,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct TankSkillKit {
    pub tank_id: u32,
    pub name: &'static str,
    pub slot_e: SkillKind,
    pub slot_space: SkillKind,
    pub slot_r: SkillKind,
}

const DEFAULT_KIT: TankSkillKit = TankSkillKit {
    tank_id: 10000001,
    name: "Iron Man",
    slot_e: SkillKind::MultiPulseBeam {
        pulses: 3,
        range: 260.0,
        dmg_mult: 0.7,
    },
    slot_space: SkillKind::ChargedAoeBlast {
        radius: 180.0,
        dmg_mult: 1.45,
        slow_ms: 2000,
        stun_ms: 0,
        knockback: 35.0,
    },
    slot_r: SkillKind::HealAndShieldAura {
        heal_pct: 0.08,
        shield_amt: 160,
        speed_ms: 3000,
        cleanse: true,
    },
};

const KIT_ASSASSIN: (SkillKind, SkillKind, SkillKind) = (
    SkillKind::DashStrike {
        dash_dist: 170.0,
        radius: 110.0,
        dmg_mult: 1.35,
        stun_ms: 900,
    },
    SkillKind::TimeCloneStealth {
        dash_dist: 120.0,
        speed_ms: 3200,
        shield_amt: 120,
        lifesteal_pct: 0.25,
    },
    SkillKind::DashStrike {
        dash_dist: 210.0,
        radius: 145.0,
        dmg_mult: 1.9,
        stun_ms: 1200,
    },
);

const KIT_BRUISER: (SkillKind, SkillKind, SkillKind) = (
    SkillKind::ChargedAoeBlast {
        radius: 165.0,
        dmg_mult: 1.35,
        slow_ms: 2200,
        stun_ms: 800,
        knockback: 55.0,
    },
    SkillKind::HealAndShieldAura {
        heal_pct: 0.12,
        shield_amt: 260,
        speed_ms: 2500,
        cleanse: true,
    },
    SkillKind::ChargedAoeBlast {
        radius: 220.0,
        dmg_mult: 1.85,
        slow_ms: 2500,
        stun_ms: 1300,
        knockback: 80.0,
    },
);

const KIT_SUPPORT: (SkillKind, SkillKind, SkillKind) = (
    SkillKind::HealAndShieldAura {
        heal_pct: 0.20,
        shield_amt: 200,
        speed_ms: 3000,
        cleanse: true,
    },
    SkillKind::ChargedAoeBlast {
        radius: 160.0,
        dmg_mult: 1.15,
        slow_ms: 2600,
        stun_ms: 700,
        knockback: 30.0,
    },
    SkillKind::HealAndShieldAura {
        heal_pct: 0.30,
        shield_amt: 320,
        speed_ms: 3500,
        cleanse: true,
    },
);

const KIT_SNIPER: (SkillKind, SkillKind, SkillKind) = (
    SkillKind::SniperPierceShot {
        range: 440.0,
        dmg_mult: 1.45,
        crit_mult: 1.5,
    },
    SkillKind::TimeCloneStealth {
        dash_dist: 110.0,
        speed_ms: 2800,
        shield_amt: 100,
        lifesteal_pct: 0.15,
    },
    SkillKind::SniperPierceShot {
        range: 520.0,
        dmg_mult: 2.1,
        crit_mult: 1.75,
    },
);

const KIT_MAGE_LIGHTNING: (SkillKind, SkillKind, SkillKind) = (
    SkillKind::ChainLightning {
        range: 300.0,
        bounces: 3,
        dmg_mult: 1.25,
        stun_ms: 700,
    },
    SkillKind::ChargedAoeBlast {
        radius: 190.0,
        dmg_mult: 1.5,
        slow_ms: 2400,
        stun_ms: 900,
        knockback: 40.0,
    },
    SkillKind::ChainLightning {
        range: 360.0,
        bounces: 5,
        dmg_mult: 1.75,
        stun_ms: 1100,
    },
);

const KIT_FIRE_POISON: (SkillKind, SkillKind, SkillKind) = (
    SkillKind::BurnPoisonZone {
        radius: 170.0,
        dmg_mult: 1.2,
        dot_dmg: 22,
        dot_ms: 3000,
    },
    SkillKind::MultiPulseBeam {
        pulses: 3,
        range: 280.0,
        dmg_mult: 0.8,
    },
    SkillKind::BurnPoisonZone {
        radius: 220.0,
        dmg_mult: 1.7,
        dot_dmg: 35,
        dot_ms: 4000,
    },
);

const KIT_GUNNER: (SkillKind, SkillKind, SkillKind) = (
    SkillKind::MultiPulseBeam {
        pulses: 4,
        range: 300.0,
        dmg_mult: 0.65,
    },
    SkillKind::ChargedAoeBlast {
        radius: 175.0,
        dmg_mult: 1.45,
        slow_ms: 1800,
        stun_ms: 0,
        knockback: 30.0,
    },
    SkillKind::MultiPulseBeam {
        pulses: 5,
        range: 340.0,
        dmg_mult: 0.85,
    },
);

const KIT_TIME_SHADOW: (SkillKind, SkillKind, SkillKind) = (
    SkillKind::TimeCloneStealth {
        dash_dist: 150.0,
        speed_ms: 3500,
        shield_amt: 150,
        lifesteal_pct: 0.25,
    },
    SkillKind::ChainLightning {
        range: 280.0,
        bounces: 3,
        dmg_mult: 1.3,
        stun_ms: 900,
    },
    SkillKind::ChargedAoeBlast {
        radius: 210.0,
        dmg_mult: 1.8,
        slow_ms: 3000,
        stun_ms: 1200,
        knockback: 45.0,
    },
);

pub fn registry() -> &'static HashMap<u32, TankSkillKit> {
    static MAP: OnceLock<HashMap<u32, TankSkillKit>> = OnceLock::new();
    MAP.get_or_init(|| {
        let specs: &[(u32, &'static str, (SkillKind, SkillKind, SkillKind))] = &[
            (10000001, "Iron Man", KIT_GUNNER),
            (10000002, "Groot", KIT_SUPPORT),
            (10000003, "Panda", KIT_BRUISER),
            (10000008, "Spider Man", KIT_TIME_SHADOW),
            (10000019, "Gundam", KIT_GUNNER),
            (10000029, "Chopper", KIT_SUPPORT),
            (10000030, "Dark Knight", KIT_TIME_SHADOW),
            (10000031, "Captain", KIT_BRUISER),
            (10000032, "Teddy Bear", KIT_SUPPORT),
            (10000033, "Pea Shooter", KIT_SNIPER),
            (10000034, "Hulk", KIT_BRUISER),
            (10000035, "Pegasus", KIT_ASSASSIN),
            (10000036, "Ngộ Không", KIT_ASSASSIN),
            (10000037, "Hồ Lô", KIT_FIRE_POISON),
            (10000038, "Ghost Rider", KIT_FIRE_POISON),
            (10000039, "Thor", KIT_MAGE_LIGHTNING),
            (10000040, "Người Sói", KIT_ASSASSIN),
            (10000041, "Legolas", KIT_SNIPER),
            (10000042, "Songoku", KIT_GUNNER),
            (10000043, "Thánh Gióng", KIT_BRUISER),
            (10000044, "Naruto", KIT_TIME_SHADOW),
            (10000045, "Bọt Biển", KIT_SUPPORT),
            (10000046, "Luffy", KIT_BRUISER),
            (10000047, "Pikachu", KIT_MAGE_LIGHTNING),
            (10000048, "Sát thủ", KIT_ASSASSIN),
            (10000049, "Transformer", KIT_GUNNER),
            (10000050, "Thợ Săn Thời Gian", KIT_TIME_SHADOW),
            (10000051, "Sơn Tinh", KIT_BRUISER),
            (10000052, "Bí Ngô Vương", KIT_FIRE_POISON),
            (10000053, "Superman", KIT_BRUISER),
            (10000054, "Ông già Noel", KIT_SUPPORT),
            (10000055, "Kakashi", KIT_TIME_SHADOW),
            (10000056, "Quan Công", KIT_ASSASSIN),
            (10000057, "Dracula", KIT_FIRE_POISON),
            (10000058, "Medusa", KIT_MAGE_LIGHTNING),
            (10000059, "Phượng Hoàng Lửa", KIT_FIRE_POISON),
            (10000060, "Minion", KIT_GUNNER),
            (10000061, "Thiên Thần", KIT_SUPPORT),
            (10000062, "Optimus Prime", KIT_GUNNER),
            (10000063, "Thạch Sanh", KIT_BRUISER),
            (10000064, "Ichigo", KIT_ASSASSIN),
            (10000065, "Tiên Cá", KIT_SUPPORT),
            (10000066, "Edwina Knight", KIT_BRUISER),
            (10000067, "Triệu Vân", KIT_ASSASSIN),
            (10000069, "Bò Cạp Độc", KIT_FIRE_POISON),
            (10000070, "Deadpool", KIT_SNIPER),
            (10000071, "Joker", KIT_FIRE_POISON),
            (10000072, "Apocalypse", KIT_BRUISER),
            (10000073, "Baymax", KIT_SUPPORT),
            (10000074, "Điêu Thuyền", KIT_SUPPORT),
            (10000075, "Lữ Bố", KIT_ASSASSIN),
            (10000076, "Kaneki - Ghoul", KIT_ASSASSIN),
            (10000077, "Zoro", KIT_ASSASSIN),
            (10000078, "Mikasa", KIT_ASSASSIN),
            (10000079, "Thủy Tinh", KIT_MAGE_LIGHTNING),
            (10000080, "Doraemon", KIT_SUPPORT),
            (10000081, "Kiếm Thần", KIT_ASSASSIN),
            (10000082, "Na Tra", KIT_FIRE_POISON),
            (10000083, "Doctor Strange", KIT_MAGE_LIGHTNING),
            (10000084, "Gia Cát Lượng", KIT_MAGE_LIGHTNING),
            (10000085, "Athena", KIT_SUPPORT),
            (10000086, "Cửu Vĩ Hồ", KIT_FIRE_POISON),
            (10000087, "Dương Tiễn", KIT_SNIPER),
            (10000088, "Gilgamesh", KIT_SNIPER),
            (10000089, "Star Lord", KIT_GUNNER),
            (10000090, "Natsu", KIT_FIRE_POISON),
            (10000091, "Tào Tháo", KIT_FIRE_POISON),
            (10000092, "Hades", KIT_FIRE_POISON),
            (10000093, "Sasuke", KIT_ASSASSIN),
            (10000094, "Lạc Long Quân", KIT_BRUISER),
            (10000095, "Kurumi", KIT_TIME_SHADOW),
            (10000096, "Kirito", KIT_ASSASSIN),
            (10000097, "Magneto", KIT_BRUISER),
            (10000098, "Tư Mã Ý", KIT_MAGE_LIGHTNING),
            (10000099, "Hoa Mộc Lan", KIT_ASSASSIN),
            (10000100, "Black Panther", KIT_ASSASSIN),
            (10000101, "Sniper", KIT_SNIPER),
            (10000102, "Saitama", KIT_BRUISER),
            (10000103, "Ngưu Ma Vương", KIT_BRUISER),
            (10000104, "Falcon", KIT_SNIPER),
            (10000105, "Hỏa Thần", KIT_FIRE_POISON),
            (10000106, "Elsa", KIT_MAGE_LIGHTNING),
            (10000107, "Hikari", KIT_SNIPER),
            (10000108, "Shadowblade", KIT_ASSASSIN),
            (10000109, "Thạch Thần", KIT_BRUISER),
            (10000110, "Aquaman", KIT_MAGE_LIGHTNING),
            (10000111, "Tsubasa", KIT_SNIPER),
            (10000112, "Chu Du", KIT_FIRE_POISON),
            (10000113, "Nữ Thần Thời Gian", KIT_TIME_SHADOW),
            (10000114, "Night Wing", KIT_ASSASSIN),
            (10000115, "Daredevil", KIT_ASSASSIN),
            (10000116, "Thiên Bồng Nguyên Soái", KIT_BRUISER),
            (10000117, "Xích Long Chiến Thần", KIT_BRUISER),
        ];

        let mut map = HashMap::with_capacity(specs.len());
        for &(tid, name, (e, sp, r)) in specs {
            map.insert(
                tid,
                TankSkillKit {
                    tank_id: tid,
                    name,
                    slot_e: e,
                    slot_space: sp,
                    slot_r: r,
                },
            );
        }
        map
    })
}

pub fn kit_for_tank(tank_id: u32) -> TankSkillKit {
    registry().get(&tank_id).copied().unwrap_or(DEFAULT_KIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_covers_all_93_catalog_tanks() {
        let reg = registry();
        assert_eq!(
            reg.len(),
            93,
            "all 93 tanks from tank_catalog.json must have kits"
        );
        let chopper = kit_for_tank(10000029);
        assert_eq!(chopper.name, "Chopper");
        assert!(matches!(
            chopper.slot_e,
            SkillKind::HealAndShieldAura { .. }
        ));
        let sniper = kit_for_tank(10000101);
        assert!(matches!(sniper.slot_r, SkillKind::SniperPierceShot { .. }));
        let kirito = kit_for_tank(10000096);
        assert!(matches!(kirito.slot_e, SkillKind::DashStrike { .. }));
    }
}
