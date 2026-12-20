# Initialize new players
execute as @a unless score @s vm_mode matches 0..7 run scoreboard players set @s vm_mode 1
execute as @a unless score @s vm_enabled matches 0..1 run scoreboard players set @s vm_enabled 1
execute as @a unless score @s vm_cd matches 0..100 run scoreboard players set @s vm_cd 0

# Decrement player cooldowns
scoreboard players remove @a[scores={vm_cd=1..}] vm_cd 1

# Keep player triggers enabled
scoreboard players enable @a vm_cycle
scoreboard players enable @a vm_toggle
scoreboard players enable @a vm_menu
scoreboard players enable @a vm_set_mode

# Handle triggers
execute as @a[scores={vm_cycle=1..}] run function veinminer:cycle_mode
execute as @a[scores={vm_toggle=1..}] run function veinminer:toggle
execute as @a[scores={vm_menu=1..}] run function veinminer:menu
execute as @a[scores={vm_set_mode=1..8}] run function veinminer:apply_set_mode
scoreboard players reset @a[scores={vm_set_mode=9..}] vm_set_mode
scoreboard players reset @a[scores={vm_set_mode=..0}] vm_set_mode

# Actionbar HUD when sneaking (if enabled)
execute if score #vm_cfg vm_hud matches 1 as @a[predicate=veinminer:sneaking,scores={vm_enabled=1,vm_mode=1..7}] run function veinminer:show_hud

# Dispatch mining check based on global Sneak Mode:
# 1 = Must Sneak (default), 0 = Always Active, 2 = Inverted (not sneaking)
execute if score #vm_cfg vm_sneak matches 1 as @a[predicate=veinminer:sneaking,scores={vm_enabled=1,vm_mode=1..7,vm_cd=0}] at @s run function veinminer:check_mined
execute if score #vm_cfg vm_sneak matches 0 as @a[scores={vm_enabled=1,vm_mode=1..7,vm_cd=0}] at @s run function veinminer:check_mined
execute if score #vm_cfg vm_sneak matches 2 as @a[predicate=!veinminer:sneaking,scores={vm_enabled=1,vm_mode=1..7,vm_cd=0}] at @s run function veinminer:check_mined

# Reset mined counters every tick
function veinminer:reset_counters