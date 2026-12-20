execute if score @s vm_mode matches 3 run function veinminer:slice_1x1
execute if score @s vm_mode matches 4 run function veinminer:slice_2x2
execute if score @s vm_mode matches 5 run function veinminer:slice_5x5
scoreboard players remove #vm_cur vm_step 1
execute if score #vm_cur vm_step matches 1.. positioned ^ ^ ^1 run function veinminer:tunnel_step