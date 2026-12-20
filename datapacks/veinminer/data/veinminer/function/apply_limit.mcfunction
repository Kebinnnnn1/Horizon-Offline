scoreboard players operation @s vm_limit = @s vm_set_limit
scoreboard players set @s vm_set_limit 0
tellraw @s [{"text":"[VeinMiner] ","color":"gold","bold":true},{"text":"Max blocks per vein set to ","color":"gray"},{"score":{"name":"@s","objective":"vm_limit"},"color":"yellow","bold":true}]
