execute if score #global vm_budget matches ..0 run return 0
execute if block ~ ~ ~ #veinminer:ores run setblock ~ ~ ~ air destroy
execute if block ~ ~ ~ air run scoreboard players remove #global vm_budget 1
execute if score #global vm_budget matches ..0 run return 0

# 6-neighbor + vertical diagonal flood-fill for ore veins
execute positioned ~1 ~ ~ if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~-1 ~ ~ if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~ ~1 ~ if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~ ~-1 ~ if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~ ~ ~1 if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~ ~ ~-1 if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~1 ~1 ~ if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~-1 ~1 ~ if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~ ~1 ~1 if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~ ~1 ~-1 if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~1 ~-1 ~ if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~-1 ~-1 ~ if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~ ~-1 ~1 if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
execute positioned ~ ~-1 ~-1 if block ~ ~ ~ #veinminer:ores run function veinminer:flood_ore
