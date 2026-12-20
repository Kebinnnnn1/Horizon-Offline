scoreboard players reset @s vm_cycle
scoreboard players add @s vm_mode 1
execute if score @s vm_mode matches 8.. run scoreboard players set @s vm_mode 0
function veinminer:announce_mode