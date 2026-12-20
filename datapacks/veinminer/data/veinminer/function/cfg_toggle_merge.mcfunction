execute store result score #vm_cfg vm_merge unless score #vm_cfg vm_merge matches 1
execute if score #vm_cfg vm_merge matches 1 run tellraw @s [{"text":"[VeinMiner] ","color":"gold"},{"text":"Merge Item Drops: ON","color":"green"}]
execute if score #vm_cfg vm_merge matches 0 run tellraw @s [{"text":"[VeinMiner] ","color":"gold"},{"text":"Merge Item Drops: OFF","color":"red"}]