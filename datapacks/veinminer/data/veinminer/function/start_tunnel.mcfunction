scoreboard players operation #global vm_budget = @s vm_limit
execute if score @s vm_mode matches 2 at @e[type=item,distance=..6,sort=nearest,limit=1] align xyz positioned ~0.5 ~0.5 ~0.5 run function veinminer:tunnel_3x3
execute if score @s vm_mode matches 3 if score #global vm_budget matches 33.. run scoreboard players set #global vm_budget 32
execute if score @s vm_mode matches 3 at @e[type=item,distance=..6,sort=nearest,limit=1] align xyz positioned ~0.5 ~0.5 ~0.5 run function veinminer:flood_tunnel
