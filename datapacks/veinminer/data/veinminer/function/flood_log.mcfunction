execute if score #global vm_budget matches ..0 run return 0
execute if block ~ ~ ~ #veinminer:logs run setblock ~ ~ ~ air destroy
execute if block ~ ~ ~ air run scoreboard players remove #global vm_budget 1
execute if score #global vm_budget matches ..0 run return 0

execute positioned ~ ~1 ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~1 ~ ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~-1 ~ ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~ ~ ~1 if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~ ~ ~-1 if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~1 ~1 ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~-1 ~1 ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~ ~1 ~1 if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~ ~1 ~-1 if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute positioned ~ ~-1 ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
