# VeinMiner 26.4 initialization
scoreboard objectives add vm_mode dummy "VeinMiner Mode"
scoreboard objectives add vm_limit dummy "VeinMiner Limit"
scoreboard objectives add vm_cycle trigger "Cycle VeinMiner Mode"
scoreboard objectives add vm_set_limit trigger "Set VeinMiner Limit"
scoreboard objectives add vm_budget dummy
scoreboard objectives add vm_ray dummy

# Mined block trackers (ores, logs, tunnelable)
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

tellraw @a [{"text":"[VeinMiner] ","color":"gold","bold":true},{"text":"Loaded! Hold ","color":"gray"},{"text":"Shift","color":"white","bold":true},{"text":" while mining. Cycle modes with ","color":"gray"},{"text":"/trigger vm_cycle","color":"yellow"}]
