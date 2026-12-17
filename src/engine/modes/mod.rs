//! Game mode modules: Occupy (capture flags), Death (best-of-3 rounds), Base (robot waves),
//! Escort (map 70 BombCarts), World Boss, and Map Mechanics (lightning, maya, portals, cow, totem).

pub mod base;
pub mod death;
pub mod death_city;
pub mod escort;
pub mod fastfood;
pub mod map_mechanics;
pub mod occupy;
pub mod quicksand;
pub mod world_boss;

/// Per-arena map/mode runtime (`BattleArena.pk[...]` mode state in the original). Lives in
/// `Arena.modes`; installed by `Arena::start_pk` and advanced by `Ev::MapTick` (`_map_tick`).
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct ModeRuntime {
    pub map_objects: bool,
    pub map_drops: Vec<super::map_objects::MapDrop>,
    pub air_drop_due_at: i64,
    pub occupy: Option<occupy::OccupyState>,
    pub death: Option<death::DeathState>,
    pub death_city: Option<death_city::DeathCityState>,
    pub base: Option<base::BaseModeState>,
    pub portals: Option<map_mechanics::PortalState>,
    pub lightning: Option<map_mechanics::LightningState>,
    pub maya: Option<map_mechanics::MayaState>,
    #[serde(skip)]
    pub pve: Option<super::pve::chapters::PveChapterRuntime>,
    pub world_boss: Option<world_boss::WorldBossState>,
    pub cows: bool,
    pub escort: bool,
    pub quicksand: bool,
}
