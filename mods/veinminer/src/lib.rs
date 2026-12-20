//! VeinMiner for Horizon 26.4:
//! - Default hotkey: `R` (configurable in Controls), supports Hold or Toggle in Settings
//! - Hold `R` + Scroll (or press `G`) to cycle patterns:
//!   Normal -> Flat -> Tunnel 1x1 -> Tunnel 2x2 -> Tunnel 5x5 -> Stairs Up 4x4 -> Stairs Down 4x4
//! - Full Modrinth-style options in Options -> Mods -> VeinMiner -> Config
//! - Works in both Singleplayer and Multiplayer via `veinminer:state` raw play channel.

mod patterns;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::{
    self, BlockDropsEvent, BreakBlockEvent, ClientHost, ClientTickPostEvent, Corner, EntityRef,
    Flow, GameMode, Hooks, IPayloadContext, IPayloadHandler, ItemStack, KeyConflictContext,
    KeyRegistration, LevelHost, MouseScrollingEvent, PayloadBytes, PayloadHandleError, PayloadId,
    Registrar, RegistrationContext, RenderGuiPostEvent, ServerHost, LevelTickPostEvent,
    SettingSpec,
};

use crate::patterns::{
    Cardinal, Pattern, canonical_group, collect_flat, collect_normal, collect_stairs,
    collect_tunnel, is_protected_block,
};

const ID: &str = "veinminer";
const KEY_ACTIVATE: &str = "activate";
const KEY_CYCLE: &str = "cycle";
const DEFAULT_ACTIVATE_KEY: &str = "key.keyboard.r";
const DEFAULT_CYCLE_KEY: &str = "key.keyboard.g";
const PAYLOAD_CHANNEL: &str = "veinminer:state";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivationMode {
    Hold,
    Toggle,
    Sneak,
    Always,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SyncedState {
    active: bool,
    pattern: Pattern,
    max_chain: u8,
    tunnel_depth: u8,
    stairs_steps: u8,
    cooldown: u8,
    merge_drops: bool,
    diagonal: bool,
}

impl Default for SyncedState {
    fn default() -> Self {
        Self {
            active: false,
            pattern: Pattern::Normal,
            max_chain: 64,
            tunnel_depth: 4,
            stairs_steps: 4,
            cooldown: 10,
            merge_drops: true,
            diagonal: true,
        }
    }
}

impl SyncedState {
    fn encode(self) -> Vec<u8> {
        let flags = (u8::from(self.active))
            | (u8::from(self.merge_drops) << 1)
            | (u8::from(self.diagonal) << 2);
        vec![
            1, // wire format version
            flags,
            self.pattern as u8,
            self.max_chain,
            self.tunnel_depth,
            self.stairs_steps,
            self.cooldown,
        ]
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 7 || bytes[0] != 1 {
            return None;
        }
        let flags = bytes[1];
        Some(Self {
            active: (flags & 1) != 0,
            merge_drops: (flags & 2) != 0,
            diagonal: (flags & 4) != 0,
            pattern: Pattern::from_u8(bytes[2]),
            max_chain: bytes[3].clamp(1, 128),
            tunnel_depth: bytes[4].clamp(1, 16),
            stairs_steps: bytes[5].clamp(1, 12),
            cooldown: bytes[6].min(60),
        })
    }
}

/// Shared server-side map of each player's latest synced VeinMiner state.
fn server_states() -> &'static Mutex<HashMap<EntityRef, SyncedState>> {
    static STATES: OnceLock<Mutex<HashMap<EntityRef, SyncedState>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

struct StatePayloadHandler;

impl IPayloadHandler for StatePayloadHandler {
    fn handle(
        &self,
        payload: PayloadBytes,
        context: &mut dyn IPayloadContext,
    ) -> Result<(), PayloadHandleError> {
        if let Ok(player) = context.player()
            && let Some(state) = SyncedState::decode(&payload.0)
        {
            if let Ok(mut map) = server_states().lock() {
                map.insert(EntityRef::from(player), state);
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct ClientState {
    pattern: Pattern,
    toggled_on: bool,
    was_activate_down: bool,
    was_cycle_down: bool,
    last_sent: Option<SyncedState>,
    hud_flash_ticks: u32,
}

impl Default for Pattern {
    fn default() -> Self {
        Pattern::Normal
    }
}

struct ActiveVein {
    breaker: EntityRef,
    positions: HashSet<[i32; 3]>,
    drops: Vec<ItemStack>,
    experience: u32,
}

struct BusyGuard<'a>(&'a AtomicBool);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct VeinMinerMod {
    client: Mutex<ClientState>,
    busy: AtomicBool,
    active_vein: Mutex<Option<ActiveVein>>,
    server_tick: AtomicU64,
    last_vein_tick: Mutex<HashMap<EntityRef, u64>>,
}

impl VeinMinerMod {
    fn read_activation_mode(host: &dyn ClientHost) -> ActivationMode {
        match host.setting(ID, "activation").as_deref() {
            Some("toggle") | Some("1") => ActivationMode::Toggle,
            Some("sneak") | Some("2") => ActivationMode::Sneak,
            Some("always") | Some("3") => ActivationMode::Always,
            _ => ActivationMode::Hold,
        }
    }

    fn build_synced_state(
        host: &dyn ClientHost,
        cs: &ClientState,
        key_down: bool,
        mode: ActivationMode,
    ) -> SyncedState {
        let active = match mode {
            ActivationMode::Hold => key_down,
            ActivationMode::Toggle => cs.toggled_on,
            ActivationMode::Sneak => host
                .local_player()
                .and_then(|p| p.is_secondary_use_active(host))
                .unwrap_or(false),
            ActivationMode::Always => true,
        };
        SyncedState {
            active,
            pattern: cs.pattern,
            max_chain: host.setting_f64("max_chain").unwrap_or(64.0).clamp(8.0, 128.0) as u8,
            tunnel_depth: host
                .setting_f64("tunnel_depth")
                .unwrap_or(4.0)
                .clamp(1.0, 16.0) as u8,
            stairs_steps: host
                .setting_f64("stairs_steps")
                .unwrap_or(4.0)
                .clamp(1.0, 12.0) as u8,
            cooldown: host.setting_f64("cooldown").unwrap_or(10.0).clamp(0.0, 60.0) as u8,
            merge_drops: host.setting_bool("merge_drops").unwrap_or(true),
            diagonal: host.setting_bool("diagonal").unwrap_or(true),
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for VeinMinerMod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        // Keybinds (appear in Horizon's Controls menu!)
        r.register_key_mapping(
            KeyRegistration::new(KEY_ACTIVATE, DEFAULT_ACTIVATE_KEY)
                .label("key.veinminer.activate")
                .context(KeyConflictContext::InGame),
        );
        r.register_key_mapping(
            KeyRegistration::new(KEY_CYCLE, DEFAULT_CYCLE_KEY)
                .label("key.veinminer.cycle")
                .context(KeyConflictContext::InGame),
        );

        // Modrinth-style Settings (appear in Options -> Mods -> VeinMiner -> Config!)
        let _ = r.register_setting(
            SettingSpec::choice(
                "activation",
                "veinminer.setting.activation",
                vec![
                    "hold".to_string(),
                    "toggle".to_string(),
                    "sneak".to_string(),
                    "always".to_string(),
                ],
                0,
            )
            .tooltip("veinminer.setting.activation.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::toggle("scroll_cycle", "veinminer.setting.scroll_cycle", true)
                .tooltip("veinminer.setting.scroll_cycle.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::range(
                "max_chain",
                "veinminer.setting.max_chain",
                8.0,
                128.0,
                4.0,
                64.0,
            )
            .tooltip("veinminer.setting.max_chain.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::range(
                "tunnel_depth",
                "veinminer.setting.tunnel_depth",
                1.0,
                16.0,
                1.0,
                4.0,
            )
            .tooltip("veinminer.setting.tunnel_depth.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::range(
                "stairs_steps",
                "veinminer.setting.stairs_steps",
                1.0,
                12.0,
                1.0,
                4.0,
            )
            .tooltip("veinminer.setting.stairs_steps.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::range("cooldown", "veinminer.setting.cooldown", 0.0, 60.0, 5.0, 10.0)
                .tooltip("veinminer.setting.cooldown.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::toggle("merge_drops", "veinminer.setting.merge_drops", true)
                .tooltip("veinminer.setting.merge_drops.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::toggle("diagonal", "veinminer.setting.diagonal", true)
                .tooltip("veinminer.setting.diagonal.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::toggle("hud", "veinminer.setting.hud", true)
                .tooltip("veinminer.setting.hud.tooltip"),
        );

        // Optional raw payload channel for client -> server state sync (never blocks vanilla clients)
        r.payload_handlers()
            .registrar("1")
            .optional()
            .play_raw(
                PayloadId(PAYLOAD_CHANNEL.into()),
                Some(Arc::new(StatePayloadHandler)),
            );
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if !host.on(ID) || !host.playing() {
            return;
        }
        let mode = Self::read_activation_mode(host);
        let act_down = host.is_down(ID, KEY_ACTIVATE);
        let cyc_down = host.is_down(ID, KEY_CYCLE);

        let to_send = {
            let mut cs = self.client.lock().unwrap_or_else(|e| e.into_inner());
            if cs.hud_flash_ticks > 0 {
                cs.hud_flash_ticks -= 1;
            }
            if mode == ActivationMode::Toggle && act_down && !cs.was_activate_down {
                cs.toggled_on = !cs.toggled_on;
                cs.hud_flash_ticks = 60;
            }
            if cyc_down && !cs.was_cycle_down {
                cs.pattern = cs.pattern.next();
                cs.hud_flash_ticks = 60;
            }
            cs.was_activate_down = act_down;
            cs.was_cycle_down = cyc_down;

            let synced = Self::build_synced_state(host, &cs, act_down, mode);
            if cs.last_sent != Some(synced) {
                cs.last_sent = Some(synced);
                Some(synced)
            } else {
                None
            }
        };

        if let Some(state) = to_send {
            let _ = host.send_payload_to_server(
                &PayloadId(PAYLOAD_CHANNEL.into()),
                PayloadBytes(state.encode()),
            );
        }
    }

    /// Hold `R` + Scroll mouse wheel to cycle patterns (Normal -> Flat -> Tunnels -> Stairs).
    fn mouse_scrolling(&self, host: &mut dyn ClientHost, event: &mut MouseScrollingEvent) -> Flow {
        if !host.on(ID) || !host.playing() {
            return Flow::Continue;
        }
        if !host.setting_bool("scroll_cycle").unwrap_or(true) {
            return Flow::Continue;
        }
        if !host.is_down(ID, KEY_ACTIVATE) {
            return Flow::Continue;
        }
        let delta = event.scroll[1];
        if delta.abs() < 0.01 {
            return Flow::Continue;
        }

        let mode = Self::read_activation_mode(host);
        let to_send = {
            let mut cs = self.client.lock().unwrap_or_else(|e| e.into_inner());
            cs.pattern = if delta > 0.0 {
                cs.pattern.prev()
            } else {
                cs.pattern.next()
            };
            cs.hud_flash_ticks = 60;
            let synced = Self::build_synced_state(host, &cs, true, mode);
            cs.last_sent = Some(synced);
            synced
        };

        let _ = host.send_payload_to_server(
            &PayloadId(PAYLOAD_CHANNEL.into()),
            PayloadBytes(to_send.encode()),
        );
        Flow::Cancel
    }

    /// Draws the color-accented VeinMiner pattern HUD pill when active or recently cycled.
    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if !host.on(ID) || !host.playing() || !host.setting_bool("hud").unwrap_or(true) {
            return;
        }
        let mode = Self::read_activation_mode(host);
        let act_down = host.is_down(ID, KEY_ACTIVATE);
        let (pattern, active, flash) = {
            let cs = self.client.lock().unwrap_or_else(|e| e.into_inner());
            let active = match mode {
                ActivationMode::Hold => act_down,
                ActivationMode::Toggle => cs.toggled_on,
                ActivationMode::Sneak => host
                    .local_player()
                    .and_then(|p| p.is_secondary_use_active(host))
                    .unwrap_or(false),
                ActivationMode::Always => true,
            };
            (cs.pattern, active, cs.hud_flash_ticks > 0)
        };

        if !active && !flash {
            return;
        }

        let status = if active { "ACTIVE" } else { "READY" };
        let line = format!("VeinMiner: {} [{}]", pattern.label(), status);
        let draw = &mut *event.draw;
        let text_w = draw.text_width(&line);
        let pad = 4.0_f32;
        let stripe = 3.0_f32;
        let w = stripe + text_w + pad * 2.0;
        let h = 14.0_f32;
        let (bx, by) = event.corners.place(Corner::BottomLeft, w, h);

        draw.fill([bx, by, w, h], 0x9910_131A);
        draw.fill([bx, by, stripe, h], pattern.color_argb());
        draw.text(
            &line,
            [bx + stripe + pad, by + 3.0],
            if active { 0xFFFF_FFFF } else { 0xFFCC_D0D8 },
            true,
        );
    }

    fn level_tick_post(&self, _: mod_api::HostSide<'_>, _: &mut LevelTickPostEvent) {
        self.server_tick.fetch_add(1, Ordering::Relaxed);
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        if self.busy.load(Ordering::Relaxed) {
            return Flow::Continue;
        }

        let Some(player) = host.players().acting_player() else {
            return Flow::Continue;
        };
        if player.game_mode(host) != Some(GameMode::Survival) {
            return Flow::Continue;
        }

        let entity = EntityRef::from(player);
        // Use synced client state if available; fallback to Shift + Normal for vanilla clients.
        let state = server_states()
            .lock()
            .ok()
            .and_then(|m| m.get(&entity).copied())
            .unwrap_or_else(|| SyncedState {
                active: player.is_secondary_use_active(host) == Some(true),
                ..SyncedState::default()
            });

        if !state.active {
            return Flow::Continue;
        }

        // Enforce cooldown (ticks)
        let now = self.server_tick.load(Ordering::Relaxed);
        if state.cooldown > 0 {
            let mut cd_map = self.last_vein_tick.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&prev) = cd_map.get(&entity)
                && now.saturating_sub(prev) < u64::from(state.cooldown)
            {
                return Flow::Continue;
            }
            cd_map.insert(entity, now);
        }

        let Some(level) = player.level(host) else {
            return Flow::Continue;
        };
        let origin = event.pos;
        let Some(origin_block) = level.block(host, origin) else {
            return Flow::Continue;
        };
        let origin_id = origin_block.id(host);
        if is_protected_block(&origin_id) {
            return Flow::Continue;
        }
        let origin_group = canonical_group(&origin_id).to_string();

        let yaw = entity
            .rotation(host)
            .map(|[y, _]| y)
            .unwrap_or(0.0);
        let facing = Cardinal::from_yaw(yaw);
        let max_blocks = usize::from(state.max_chain).max(1);

        let positions = match state.pattern {
            Pattern::Normal => collect_normal(origin, max_blocks, state.diagonal, |pos| {
                level
                    .block(host, pos)
                    .map(|b| {
                        let id = b.id(host);
                        !is_protected_block(&id) && canonical_group(&id) == origin_group
                    })
                    .unwrap_or(false)
            }),
            Pattern::Flat => collect_flat(origin, max_blocks, state.diagonal, |pos| {
                level
                    .block(host, pos)
                    .map(|b| {
                        let id = b.id(host);
                        !is_protected_block(&id) && canonical_group(&id) == origin_group
                    })
                    .unwrap_or(false)
            }),
            Pattern::Tunnel1x1 => collect_tunnel(
                origin,
                facing,
                1,
                1,
                i32::from(state.tunnel_depth),
                max_blocks,
                |pos| {
                    level
                        .block(host, pos)
                        .map(|b| !is_protected_block(&b.id(host)))
                        .unwrap_or(false)
                },
            ),
            Pattern::Tunnel2x2 => collect_tunnel(
                origin,
                facing,
                2,
                2,
                i32::from(state.tunnel_depth),
                max_blocks,
                |pos| {
                    level
                        .block(host, pos)
                        .map(|b| !is_protected_block(&b.id(host)))
                        .unwrap_or(false)
                },
            ),
            Pattern::Tunnel5x5 => collect_tunnel(
                origin,
                facing,
                5,
                5,
                i32::from(state.tunnel_depth),
                max_blocks,
                |pos| {
                    level
                        .block(host, pos)
                        .map(|b| !is_protected_block(&b.id(host)))
                        .unwrap_or(false)
                },
            ),
            Pattern::StairsUp4x4 => collect_stairs(
                origin,
                facing,
                i32::from(state.stairs_steps),
                true,
                max_blocks,
                |pos| {
                    level
                        .block(host, pos)
                        .map(|b| !is_protected_block(&b.id(host)))
                        .unwrap_or(false)
                },
            ),
            Pattern::StairsDown4x4 => collect_stairs(
                origin,
                facing,
                i32::from(state.stairs_steps),
                false,
                max_blocks,
                |pos| {
                    level
                        .block(host, pos)
                        .map(|b| !is_protected_block(&b.id(host)))
                        .unwrap_or(false)
                },
            ),
        };

        if positions.len() <= 1 {
            return Flow::Continue;
        }

        if self.busy.swap(true, Ordering::Relaxed) {
            return Flow::Continue;
        }
        let _guard = BusyGuard(&self.busy);

        if state.merge_drops {
            let set: HashSet<[i32; 3]> = positions.iter().copied().collect();
            *self.active_vein.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActiveVein {
                breaker: entity,
                positions: set,
                drops: Vec::new(),
                experience: 0,
            });
        }

        for pos in positions {
            let broken = player.destroy_block(host, pos, false);
            if pos == origin && !broken {
                let _ = self
                    .active_vein
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                return Flow::Continue;
            }
        }

        if state.merge_drops
            && let Some(active) = self
                .active_vein
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
        {
            for stack in merge_stacks(host, active.drops) {
                let _ = level.pop_resource(host, origin, stack);
            }
            if active.experience > 0 {
                let [x, y, z] = origin.map(|v| f64::from(v) + 0.5);
                level.award_experience(host, x, y, z, active.experience);
            }
        }

        Flow::Cancel
    }

    fn block_drops(&self, _: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
        if !self.busy.load(Ordering::Relaxed) {
            return Flow::Continue;
        }
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let mut guard = self.active_vein.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = guard.as_mut()
            && event.breaker_entity == Some(active.breaker)
            && active.positions.contains(&pos)
        {
            active
                .drops
                .extend(event.drops.drain(..).map(|drop| drop.stack));
            active.experience = active
                .experience
                .saturating_add(std::mem::take(&mut event.experience));
        }
        Flow::Continue
    }
}

fn merge_stacks(host: &dyn ServerHost, stacks: Vec<ItemStack>) -> Vec<ItemStack> {
    let mut merged: Vec<ItemStack> = Vec::new();
    for mut stack in stacks {
        let max_stack = host.max_stack_size(stack.item()).unwrap_or(64);
        let mut remaining = stack.count();
        for existing in &mut merged {
            if remaining == 0 {
                break;
            }
            if existing.count() < max_stack && existing.is_stackable_with(&stack) {
                let move_count = (max_stack - existing.count()).min(remaining);
                if existing.set_count(existing.count() + move_count).is_ok() {
                    remaining -= move_count;
                }
            }
        }
        if remaining > 0 && (remaining == stack.count() || stack.set_count(remaining).is_ok()) {
            merged.push(stack);
        }
    }
    merged
}
