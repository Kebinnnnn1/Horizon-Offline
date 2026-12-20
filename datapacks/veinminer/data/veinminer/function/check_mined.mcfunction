# Detect which group was mined this tick
tag @s remove vm_hit_ore
tag @s remove vm_hit_log
tag @s remove vm_hit_tunnel

execute if score @s vm_m_coal matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_dcoal matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_iron matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_diron matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_cop matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_dcop matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_gold matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_dgold matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_red matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_dred matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_lap matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_dlap matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_dia matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_ddia matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_em matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_dem matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_ngold matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_nquar matches 1.. run tag @s add vm_hit_ore
execute if score @s vm_m_deb matches 1.. run tag @s add vm_hit_ore

execute if score @s vm_m_oak matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_spruce matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_birch matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_jungle matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_acacia matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_darkoak matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_mangrove matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_cherry matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_crimson matches 1.. run tag @s add vm_hit_log
execute if score @s vm_m_warped matches 1.. run tag @s add vm_hit_log

execute if score @s vm_m_stone matches 1.. run tag @s add vm_hit_tunnel
execute if score @s vm_m_deep matches 1.. run tag @s add vm_hit_tunnel
execute if score @s vm_m_nether matches 1.. run tag @s add vm_hit_tunnel
execute if score @s vm_m_dirt matches 1.. run tag @s add vm_hit_tunnel
execute if score @s vm_m_gravel matches 1.. run tag @s add vm_hit_tunnel
execute if score @s vm_m_sand matches 1.. run tag @s add vm_hit_tunnel

# Mode 1 (VEIN) or Mode 3 (ALL CONNECTED) for ores
execute if entity @s[tag=vm_hit_ore,scores={vm_mode=1}] run function veinminer:start_ore
execute if entity @s[tag=vm_hit_ore,scores={vm_mode=3}] run function veinminer:start_ore

# Mode 1 (VEIN) or Mode 3 (ALL CONNECTED) for logs
execute if entity @s[tag=vm_hit_log,scores={vm_mode=1}] run function veinminer:start_log
execute if entity @s[tag=vm_hit_log,scores={vm_mode=3}] run function veinminer:start_log

# Mode 2 (3x3 TUNNEL) or Mode 3 (ALL CONNECTED) for tunnelable blocks
execute if entity @s[tag=vm_hit_tunnel,scores={vm_mode=2}] run function veinminer:start_tunnel
execute if entity @s[tag=vm_hit_tunnel,scores={vm_mode=3}] run function veinminer:start_tunnel
