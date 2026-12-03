# CLI reference

```text
easypeasyeffects              open the window (starts the engine if needed)
easypeasyeffects gui          same; --no-spawn to never start the engine
easypeasyeffects daemon       run the engine (usually the systemd user service)
easypeasyeffects ctl …        drive the running engine
```

`ctl` talks to the engine through `$XDG_RUNTIME_DIR/easypeasyeffects.sock`.
Add `--json` before the command to print the state as JSON.

| Command | Example | What it does |
|---|---|---|
| `status` | `ctl status` | Microphone, output and effect chain with every setting. |
| `input <device>` | `ctl input "USB Microphone"` · `ctl input default` | Microphone to clean up (node name or description). |
| `target <sink>` | `ctl target none` | Output that also receives the cleaned voice, or `none`. |
| `name <name>` | `ctl name "Clean mic"` | Rename the virtual microphone. |
| `bypass [on\|off\|toggle]` | `ctl bypass` | Skip every effect. |
| `gain <in\|out> <dB>` | `ctl gain in -- -6` | Input or output gain (write `--` before a negative value). |
| `add <kind> [--at N]` | `ctl add gate --at 2` | Add `denoise`, `gate`, `eq`, `comp`, `autogain`, `pitch` or `limiter`. |
| `remove <id>` | `ctl remove pitch1` | Remove an effect. |
| `move <id> <up\|down\|±N>` | `ctl move limiter1 down` | Move an effect in the chain. |
| `toggle <id> [on\|off\|toggle]` | `ctl toggle gate1 on` | Turn an effect on or off. |
| `set <id> <setting> <value>` | `ctl set comp1 ratio 4` · `ctl set eq1 b2.gain 3` | Change a setting (names in `status`). |
| `band <id> add` / `band <id> remove <n>` | `ctl band eq1 remove 3` | Add or remove an equalizer band. |
| `reset <id>` | `ctl reset comp1` | Back to the effect's defaults. |
| `preset list\|load\|save\|delete [name]` | `ctl preset save Streaming` | Presets. |
| `quit` | `ctl quit` | Stop the engine (the virtual microphone disappears). |

`status` shows *(picked by …)* next to the microphone while another program
(VeeMeeter) chooses it through the socket's `manage` command.

Effect ids are the kind's short name plus a number: `denoise1`, `gate1`,
`eq1`, `comp1`, `autogain1`, `pitch1`, `limiter1`. Equalizer bands are
numbered from 1: `b1.freq`, `b1.gain`, `b1.q`, `b1.kind` (0 low cut,
1 low shelf, 2 peak, 3 high shelf, 4 high cut).
