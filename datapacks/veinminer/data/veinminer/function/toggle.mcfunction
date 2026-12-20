scoreboard players reset @s vm_toggle
execute if score @s vm_enabled matches 1 store result score @s vm_enabled run scoreboard players set #tmp vm_enabled 0
execute if score @s vm_enabled matches 0 run tellraw @s [{"text":"[VeinMiner] ","color":"gold","bold":true},{"text":"Disabled","color":"red","bold":true}]
execute unless score #tmp vm_enabled matches 0 run scoreboard players set @s vm_enabled 1
execute unless score #tmp vm_enabled matches 0 run tellraw @s [{"text":"[VeinMiner] ","color":"gold","bold":true},{"text":"Enabled","color":"green","bold":true}]
scoreboard players reset #tmp vm_enabled