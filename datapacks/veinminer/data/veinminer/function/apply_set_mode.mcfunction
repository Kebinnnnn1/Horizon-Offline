# vm_set_mode uses 1..8 (8 maps to 0 = Off)
execute if score @s vm_set_mode matches 1 run scoreboard players set @s vm_mode 1
execute if score @s vm_set_mode matches 2 run scoreboard players set @s vm_mode 2
execute if score @s vm_set_mode matches 3 run scoreboard players set @s vm_mode 3
execute if score @s vm_set_mode matches 4 run scoreboard players set @s vm_mode 4
execute if score @s vm_set_mode matches 5 run scoreboard players set @s vm_mode 5
execute if score @s vm_set_mode matches 6 run scoreboard players set @s vm_mode 6
execute if score @s vm_set_mode matches 7 run scoreboard players set @s vm_mode 7
execute if score @s vm_set_mode matches 8 run scoreboard players set @s vm_mode 0
scoreboard players reset @s vm_set_mode
function veinminer:announce_mode