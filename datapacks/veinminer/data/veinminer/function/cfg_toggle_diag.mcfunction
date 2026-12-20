execute store result score #vm_cfg vm_diag unless score #vm_cfg vm_diag matches 1
execute if score #vm_cfg vm_diag matches 1 run tellraw @s [{"text":"[VeinMiner] ","color":"gold"},{"text":"Diagonal Search: ON (26-neighbor)","color":"green"}]
execute if score #vm_cfg vm_diag matches 0 run tellraw @s [{"text":"[VeinMiner] ","color":"gold"},{"text":"Diagonal Search: OFF (6-face)","color":"red"}]