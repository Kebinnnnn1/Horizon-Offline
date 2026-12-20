# VeinMiner 26.4 initialization
scoreboard objectives add vm_mode dummy "VeinMiner Pattern"
scoreboard objectives add vm_enabled dummy "VeinMiner Enabled"
scoreboard objectives add vm_cd dummy "VeinMiner Cooldown"
scoreboard objectives add vm_budget dummy
scoreboard objectives add vm_step dummy
scoreboard objectives add vm_ray dummy
scoreboard objectives add vm_hud_t dummy

# Global config objectives (stored on fake player #vm_cfg)
scoreboard objectives add vm_sneak dummy
scoreboard objectives add vm_max dummy
scoreboard objectives add vm_tdepth dummy
scoreboard objectives add vm_ssteps dummy
scoreboard objectives add vm_cd_cfg dummy
scoreboard objectives add vm_merge dummy
scoreboard objectives add vm_diag dummy
scoreboard objectives add vm_hud dummy

# Player triggers (non-OP friendly)
scoreboard objectives add vm_cycle trigger "Cycle Pattern"
scoreboard objectives add vm_toggle trigger "Toggle VeinMiner"
scoreboard objectives add vm_menu trigger "VeinMiner Menu"
scoreboard objectives add vm_set_mode trigger "Select Pattern"

# Default global settings (only set if unset)
execute unless score #vm_cfg vm_sneak matches 0..2 run scoreboard players set #vm_cfg vm_sneak 1
execute unless score #vm_cfg vm_max matches 8..128 run scoreboard players set #vm_cfg vm_max 64
execute unless score #vm_cfg vm_tdepth matches 1..16 run scoreboard players set #vm_cfg vm_tdepth 4
execute unless score #vm_cfg vm_ssteps matches 1..12 run scoreboard players set #vm_cfg vm_ssteps 4
execute unless score #vm_cfg vm_cd_cfg matches 0..60 run scoreboard players set #vm_cfg vm_cd_cfg 10
execute unless score #vm_cfg vm_merge matches 0..1 run scoreboard players set #vm_cfg vm_merge 1
execute unless score #vm_cfg vm_diag matches 0..1 run scoreboard players set #vm_cfg vm_diag 1
execute unless score #vm_cfg vm_hud matches 0..1 run scoreboard players set #vm_cfg vm_hud 1

# Mined block trackers
scoreboard objectives add vm_m_coal minecraft.mined:minecraft.coal_ore
scoreboard objectives add vm_m_dcoal minecraft.mined:minecraft.deepslate_coal_ore
scoreboard objectives add vm_m_iron minecraft.mined:minecraft.iron_ore
scoreboard objectives add vm_m_diron minecraft.mined:minecraft.deepslate_iron_ore
scoreboard objectives add vm_m_cop minecraft.mined:minecraft.copper_ore
scoreboard objectives add vm_m_dcop minecraft.mined:minecraft.deepslate_copper_ore
scoreboard objectives add vm_m_gold minecraft.mined:minecraft.gold_ore
scoreboard objectives add vm_m_dgold minecraft.mined:minecraft.deepslate_gold_ore
scoreboard objectives add vm_m_red minecraft.mined:minecraft.redstone_ore
scoreboard objectives add vm_m_dred minecraft.mined:minecraft.deepslate_redstone_ore
scoreboard objectives add vm_m_lap minecraft.mined:minecraft.lapis_ore
scoreboard objectives add vm_m_dlap minecraft.mined:minecraft.deepslate_lapis_ore
scoreboard objectives add vm_m_dia minecraft.mined:minecraft.diamond_ore
scoreboard objectives add vm_m_ddia minecraft.mined:minecraft.deepslate_diamond_ore
scoreboard objectives add vm_m_em minecraft.mined:minecraft.emerald_ore
scoreboard objectives add vm_m_dem minecraft.mined:minecraft.deepslate_emerald_ore
scoreboard objectives add vm_m_ngold minecraft.mined:minecraft.nether_gold_ore
scoreboard objectives add vm_m_nquar minecraft.mined:minecraft.nether_quartz_ore
scoreboard objectives add vm_m_deb minecraft.mined:minecraft.ancient_debris

scoreboard objectives add vm_m_oak minecraft.mined:minecraft.oak_log
scoreboard objectives add vm_m_spruce minecraft.mined:minecraft.spruce_log
scoreboard objectives add vm_m_birch minecraft.mined:minecraft.birch_log
scoreboard objectives add vm_m_jungle minecraft.mined:minecraft.jungle_log
scoreboard objectives add vm_m_acacia minecraft.mined:minecraft.acacia_log
scoreboard objectives add vm_m_darkoak minecraft.mined:minecraft.dark_oak_log
scoreboard objectives add vm_m_mangrove minecraft.mined:minecraft.mangrove_log
scoreboard objectives add vm_m_cherry minecraft.mined:minecraft.cherry_log
scoreboard objectives add vm_m_crimson minecraft.mined:minecraft.crimson_stem
scoreboard objectives add vm_m_warped minecraft.mined:minecraft.warped_stem

scoreboard objectives add vm_m_stone minecraft.mined:minecraft.stone
scoreboard objectives add vm_m_deep minecraft.mined:minecraft.deepslate
scoreboard objectives add vm_m_nether minecraft.mined:minecraft.netherrack
scoreboard objectives add vm_m_dirt minecraft.mined:minecraft.dirt
scoreboard objectives add vm_m_gravel minecraft.mined:minecraft.gravel
scoreboard objectives add vm_m_sand minecraft.mined:minecraft.sand
scoreboard objectives add vm_m_tuff minecraft.mined:minecraft.tuff
scoreboard objectives add vm_m_gran minecraft.mined:minecraft.granite
scoreboard objectives add vm_m_dior minecraft.mined:minecraft.diorite
scoreboard objectives add vm_m_and minecraft.mined:minecraft.andesite

tellraw @a [{"text":"[VeinMiner] ","color":"gold","bold":true},{"text":"26.4 Loaded! ","color":"white"},{"text":"[Open Menu]","color":"green","bold":true,"click_event":{"action":"run_command","command":"/trigger vm_menu"}},{"text":"  ","color":"gray"},{"text":"[Cycle Pattern]","color":"yellow","bold":true,"click_event":{"action":"run_command","command":"/trigger vm_cycle"}},{"text":"  (OPs: /function veinminer:config)","color":"gray"}]