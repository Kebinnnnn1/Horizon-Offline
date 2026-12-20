//! Pattern geometry and vein-grouping logic for VeinMiner 26.4.

use std::collections::{HashSet, VecDeque};

pub const MAX_RADIUS: i32 = 16;

/// Exact cycling patterns matching the VeinMiner Pattern Config UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Pattern {
    Normal = 0,
    Flat = 1,
    Tunnel1x1 = 2,
    Tunnel2x2 = 3,
    Tunnel5x5 = 4,
    StairsUp4x4 = 5,
    StairsDown4x4 = 6,
}

impl Pattern {
    pub const COUNT: u8 = 7;

    pub fn from_u8(v: u8) -> Self {
        match v % Self::COUNT {
            0 => Self::Normal,
            1 => Self::Flat,
            2 => Self::Tunnel1x1,
            3 => Self::Tunnel2x2,
            4 => Self::Tunnel5x5,
            5 => Self::StairsUp4x4,
            _ => Self::StairsDown4x4,
        }
    }

    pub fn next(self) -> Self {
        Self::from_u8((self as u8 + 1) % Self::COUNT)
    }

    pub fn prev(self) -> Self {
        Self::from_u8((self as u8 + Self::COUNT - 1) % Self::COUNT)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Flat => "Flat",
            Self::Tunnel1x1 => "Tunnel 1x1",
            Self::Tunnel2x2 => "Tunnel 2x2",
            Self::Tunnel5x5 => "Tunnel 5x5",
            Self::StairsUp4x4 => "Stairs Up 4x4",
            Self::StairsDown4x4 => "Stairs Down 4x4",
        }
    }

    /// Accent color matching the Modrinth VeinMiner pattern UI (ARGB).
    pub fn color_argb(self) -> u32 {
        match self {
            Self::Normal => 0xFF55DD55,       // Green
            Self::Flat => 0xFF55AAFF,         // Blue
            Self::Tunnel1x1 => 0xFFF2C15A,    // Yellow
            Self::Tunnel2x2 => 0xFFF08C32,    // Orange
            Self::Tunnel5x5 => 0xFFE85B2A,    // Red-Orange
            Self::StairsUp4x4 => 0xFFA569E8,  // Purple
            Self::StairsDown4x4 => 0xFFC58AF9,// Light Purple
        }
    }
}

/// Cardinal horizontal facing derived from Minecraft player yaw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cardinal {
    South, // +Z
    West,  // -X
    North, // -Z
    East,  // +X
}

impl Cardinal {
    pub fn from_yaw(yaw: f32) -> Self {
        let idx = (yaw / 90.0 + 0.5).floor() as i32 & 3;
        match idx {
            0 => Self::South,
            1 => Self::West,
            2 => Self::North,
            _ => Self::East,
        }
    }

    /// Forward unit vector `(dx, dz)` and right unit vector `(rx, rz)`.
    pub fn basis(self) -> ([i32; 2], [i32; 2]) {
        match self {
            Self::South => ([0, 1], [-1, 0]),
            Self::West => ([-1, 0], [0, -1]),
            Self::North => ([0, -1], [1, 0]),
            Self::East => ([1, 0], [0, 1]),
        }
    }
}

/// Blocks that must never be auto-broken by tunnel/stairs/flat patterns.
pub fn is_protected_block(block_id: &str) -> bool {
    matches!(
        block_id,
        "minecraft:air"
            | "minecraft:cave_air"
            | "minecraft:void_air"
            | "minecraft:bedrock"
            | "minecraft:barrier"
            | "minecraft:command_block"
            | "minecraft:chain_command_block"
            | "minecraft:repeating_command_block"
            | "minecraft:structure_block"
            | "minecraft:jigsaw"
            | "minecraft:end_portal"
            | "minecraft:end_portal_frame"
            | "minecraft:nether_portal"
            | "minecraft:spawner"
            | "minecraft:trial_spawner"
            | "minecraft:vault"
            | "minecraft:chest"
            | "minecraft:trapped_chest"
            | "minecraft:ender_chest"
            | "minecraft:barrel"
            | "minecraft:shulker_box"
            | "minecraft:obsidian"
            | "minecraft:crying_obsidian"
            | "minecraft:reinforced_deepslate"
            | "minecraft:water"
            | "minecraft:lava"
    ) || block_id.ends_with("_shulker_box")
}

/// Canonical vein group ID so stone + deepslate ore variants mine together cleanly.
pub fn canonical_group(block_id: &str) -> &str {
    match block_id {
        "minecraft:coal_ore" | "minecraft:deepslate_coal_ore" => "ore:coal",
        "minecraft:iron_ore" | "minecraft:deepslate_iron_ore" => "ore:iron",
        "minecraft:copper_ore" | "minecraft:deepslate_copper_ore" => "ore:copper",
        "minecraft:gold_ore" | "minecraft:deepslate_gold_ore" | "minecraft:nether_gold_ore" => {
            "ore:gold"
        }
        "minecraft:redstone_ore" | "minecraft:deepslate_redstone_ore" => "ore:redstone",
        "minecraft:emerald_ore" | "minecraft:deepslate_emerald_ore" => "ore:emerald",
        "minecraft:lapis_ore" | "minecraft:deepslate_lapis_ore" => "ore:lapis",
        "minecraft:diamond_ore" | "minecraft:deepslate_diamond_ore" => "ore:diamond",
        _ => block_id,
    }
}

/// 3D connected vein BFS (`Normal` pattern).
pub fn collect_normal<F>(
    origin: [i32; 3],
    max_blocks: usize,
    diagonal: bool,
    mut matches: F,
) -> Vec<[i32; 3]>
where
    F: FnMut([i32; 3]) -> bool,
{
    if max_blocks == 0 {
        return Vec::new();
    }
    let mut result = Vec::with_capacity(max_blocks.min(64));
    let mut visited = HashSet::with_capacity(max_blocks.min(64));
    let mut queue = VecDeque::new();
    visited.insert(origin);
    queue.push_back(origin);

    while let Some(pos) = queue.pop_front() {
        result.push(pos);
        if result.len() >= max_blocks {
            break;
        }
        for dx in -1..=1_i32 {
            for dy in -1..=1_i32 {
                for dz in -1..=1_i32 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    if !diagonal && (dx.abs() + dy.abs() + dz.abs()) > 1 {
                        continue;
                    }
                    let next = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                    if (next[0] - origin[0]).abs() > MAX_RADIUS
                        || (next[1] - origin[1]).abs() > MAX_RADIUS
                        || (next[2] - origin[2]).abs() > MAX_RADIUS
                        || visited.contains(&next)
                    {
                        continue;
                    }
                    visited.insert(next);
                    if matches(next) {
                        queue.push_back(next);
                    }
                }
            }
        }
    }
    result
}

/// 2D horizontal plane BFS on the same Y level (`Flat` pattern).
pub fn collect_flat<F>(
    origin: [i32; 3],
    max_blocks: usize,
    diagonal: bool,
    mut matches: F,
) -> Vec<[i32; 3]>
where
    F: FnMut([i32; 3]) -> bool,
{
    if max_blocks == 0 {
        return Vec::new();
    }
    let mut result = Vec::with_capacity(max_blocks.min(64));
    let mut visited = HashSet::with_capacity(max_blocks.min(64));
    let mut queue = VecDeque::new();
    visited.insert(origin);
    queue.push_back(origin);

    while let Some(pos) = queue.pop_front() {
        result.push(pos);
        if result.len() >= max_blocks {
            break;
        }
        for dx in -1..=1_i32 {
            for dz in -1..=1_i32 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                if !diagonal && (dx.abs() + dz.abs()) > 1 {
                    continue;
                }
                let next = [pos[0] + dx, origin[1], pos[2] + dz];
                if (next[0] - origin[0]).abs() > MAX_RADIUS
                    || (next[2] - origin[2]).abs() > MAX_RADIUS
                    || visited.contains(&next)
                {
                    continue;
                }
                visited.insert(next);
                if matches(next) {
                    queue.push_back(next);
                }
            }
        }
    }
    result
}

/// Generates a directional tunnel (`1x1`, `2x2`, or `5x5`) forward in the player's facing direction.
pub fn collect_tunnel<F>(
    origin: [i32; 3],
    facing: Cardinal,
    width: i32,
    height: i32,
    depth: i32,
    max_blocks: usize,
    mut can_break: F,
) -> Vec<[i32; 3]>
where
    F: FnMut([i32; 3]) -> bool,
{
    let ([fx, fz], [rx, rz]) = facing.basis();
    let half_w_min = -(width - 1) / 2;
    let half_w_max = width / 2;
    let y_min = if height <= 2 { 0 } else { -(height / 2) };
    let y_max = y_min + height - 1;

    let mut result = vec![origin];
    let mut seen = HashSet::new();
    seen.insert(origin);

    for d in 0..depth.max(1) {
        for dy in y_min..=y_max {
            for w in half_w_min..=half_w_max {
                if result.len() >= max_blocks {
                    return result;
                }
                let pos = [
                    origin[0] + fx * d + rx * w,
                    origin[1] + dy,
                    origin[2] + fz * d + rz * w,
                ];
                if seen.insert(pos) && can_break(pos) {
                    result.push(pos);
                }
            }
        }
    }
    result
}

/// Generates a 4-wide × 4-tall ascending (`up = true`) or descending (`up = false`) staircase.
pub fn collect_stairs<F>(
    origin: [i32; 3],
    facing: Cardinal,
    steps: i32,
    up: bool,
    max_blocks: usize,
    mut can_break: F,
) -> Vec<[i32; 3]>
where
    F: FnMut([i32; 3]) -> bool,
{
    let ([fx, fz], [rx, rz]) = facing.basis();
    let y_step = if up { 1 } else { -1 };

    let mut result = vec![origin];
    let mut seen = HashSet::new();
    seen.insert(origin);

    for s in 0..steps.max(1) {
        for dy in 0..4_i32 {
            for w in -1..=2_i32 {
                if result.len() >= max_blocks {
                    return result;
                }
                let pos = [
                    origin[0] + fx * s + rx * w,
                    origin[1] + s * y_step + dy,
                    origin[2] + fz * s + rz * w,
                ];
                if seen.insert(pos) && can_break(pos) {
                    result.push(pos);
                }
            }
        }
    }
    result
}
