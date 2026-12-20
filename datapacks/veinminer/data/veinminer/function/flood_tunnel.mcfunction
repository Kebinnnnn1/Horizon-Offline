execute if score #global vm_budget matches ..0 run return 0
execute if block ~ ~ ~ #veinminer:tunnelable run setblock ~ ~ ~ air destroy
execute if block ~ ~ ~ air run scoreboard players remove #global vm_budget 1
execute if score #global vm_budget matches ..0 run return 0

execute positioned ~1 ~ ~ if block ~ ~ ~ #veinminer:tunnelable run function veinminer:flood_tunnel
execute positioned ~-1 ~ ~ if block ~ ~ ~ #veinminer:tunnelable run function veinminer:flood_tunnel
execute positioned ~ ~1 ~ if block ~ ~ ~ #veinminer:tunnelable run function veinminer:flood_tunnel
execute positioned ~ ~-1 ~ if block ~ ~ ~ #veinminer:tunnelable run function veinminer:flood_tunnel
execute positioned ~ ~ ~1 if block ~ ~ ~ #veinminer:tunnelable run function veinminer:flood_tunnel
execute positioned ~ ~ ~-1 if block ~ ~ ~ #veinminer:tunnelable run function veinminer:flood_tunnel
