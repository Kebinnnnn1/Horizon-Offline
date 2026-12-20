execute if score #vm_cur vm_budget matches 1.. if block ~ ~ ~ #veinminer:logs run setblock ~ ~ ~ air destroy
execute if score #vm_cur vm_budget matches 1.. run scoreboard players remove #vm_cur vm_budget 1
execute if score #vm_cur vm_budget matches 1.. positioned ~ ~1 ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute if score #vm_cur vm_budget matches 1.. positioned ~1 ~ ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute if score #vm_cur vm_budget matches 1.. positioned ~-1 ~ ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute if score #vm_cur vm_budget matches 1.. positioned ~ ~ ~1 if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute if score #vm_cur vm_budget matches 1.. positioned ~ ~ ~-1 if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute if score #vm_cfg vm_diag matches 1 if score #vm_cur vm_budget matches 1.. positioned ~1 ~1 ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute if score #vm_cfg vm_diag matches 1 if score #vm_cur vm_budget matches 1.. positioned ~-1 ~1 ~ if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute if score #vm_cfg vm_diag matches 1 if score #vm_cur vm_budget matches 1.. positioned ~ ~1 ~1 if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log
execute if score #vm_cfg vm_diag matches 1 if score #vm_cur vm_budget matches 1.. positioned ~ ~1 ~-1 if block ~ ~ ~ #veinminer:logs run function veinminer:flood_log