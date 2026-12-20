function veinminer:slice_4x4
scoreboard players remove #vm_cur vm_step 1
execute if score @s vm_mode matches 6 if score #vm_cur vm_step matches 1.. positioned ^ ^1 ^1 run function veinminer:stairs_step
execute if score @s vm_mode matches 7 if score #vm_cur vm_step matches 1.. positioned ^ ^-1 ^1 run function veinminer:stairs_step