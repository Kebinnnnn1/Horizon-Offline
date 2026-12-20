# Ensure every player has defaults & triggers enabled
execute as @a unless score @s vm_mode matches 0..3 run scoreboard players set @s vm_mode 1
execute as @a unless score @s vm_limit matches 4..64 run scoreboard players set @s vm_limit 48
scoreboard players enable @a vm_cycle
scoreboard players enable @a vm_set_limit

# Handle /trigger vm_cycle
execute as @a[scores={vm_cycle=1..}] run function veinminer:cycle_mode

# Handle /trigger vm_set_limit set <N>
execute as @a[scores={vm_set_limit=4..64}] run function veinminer:apply_limit
scoreboard players reset @a[scores={vm_set_limit=..3}] vm_set_limit
scoreboard players reset @a[scores={vm_set_limit=65..}] vm_set_limit

# Trigger mining for sneaking players with active mode (1..3)
execute as @a[predicate=veinminer:sneaking,scores={vm_mode=1..3}] at @s run function veinminer:check_mined

# Reset all mined counters every tick
function veinminer:reset_counters
