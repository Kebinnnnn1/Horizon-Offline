scoreboard players set @s vm_cycle 0
scoreboard players add @s vm_mode 1
execute if score @s vm_mode matches 4.. run scoreboard players set @s vm_mode 0

execute if score @s vm_mode matches 0 run title @s actionbar [{"text":"VeinMiner: ","color":"gray"},{"text":"OFF","color":"red","bold":true}]
execute if score @s vm_mode matches 1 run title @s actionbar [{"text":"VeinMiner: ","color":"gray"},{"text":"VEIN (Ores & Logs)","color":"gold","bold":true}]
execute if score @s vm_mode matches 2 run title @s actionbar [{"text":"VeinMiner: ","color":"gray"},{"text":"3x3 TUNNEL","color":"aqua","bold":true}]
execute if score @s vm_mode matches 3 run title @s actionbar [{"text":"VeinMiner: ","color":"gray"},{"text":"ALL CONNECTED","color":"green","bold":true}]
