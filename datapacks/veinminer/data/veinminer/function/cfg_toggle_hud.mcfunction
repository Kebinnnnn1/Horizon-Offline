execute store result score #vm_cfg vm_hud unless score #vm_cfg vm_hud matches 1
execute if score #vm_cfg vm_hud matches 1 run tellraw @s [{"text":"[VeinMiner] ","color":"gold"},{"text":"Actionbar HUD: ON","color":"green"}]
execute if score #vm_cfg vm_hud matches 0 run tellraw @s [{"text":"[VeinMiner] ","color":"gold"},{"text":"Actionbar HUD: OFF","color":"red"}]