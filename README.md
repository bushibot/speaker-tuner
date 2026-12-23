# Speaker Tuner

See, test and time-align your speakers on Linux, from Steam, with a controller.

![Speaker Tuner showing a 5.1 layout](docs/screenshot.png)

- **Test:** plays a short sound through one speaker at a time and lights it up on a map of the room. The layout follows your output: stereo, 2.1, quad, 5.1, 7.1 and so on.
- **Look:** shows what the computer is really sending (channels, sample rate, channel order, volume) and, over HDMI, what your TV or receiver says it accepts.
- **Tune:** enter how far each speaker is from your seat. Closer speakers are delayed so every sound arrives together. You can also turn individual speakers down, or mark one as not connected so its sound plays from its neighbours.

## Install

Download `speaker-tuner` from the [latest release](https://github.com/bushibot/speaker-tuner/releases/latest), then:

```sh
chmod +x speaker-tuner
./speaker-tuner --install
```

It's one file, it goes in your home folder, and it needs no root. If Steam is running, it asks Steam to add it to your library. Otherwise use **Games > Add a Non-Steam Game** in Steam.

| Your system | Speaker test | Tuning |
|---|---|---|
| WirePlumber 0.5+ (SteamOS, Bazzite, current Fedora and Arch, Debian 13) | Yes | Yes, invisibly in front of your normal output |
| PipeWire with older WirePlumber (Ubuntu 24.04, Mint 22, Debian 12) | Yes | Yes, as a separate output called "Speaker Tuner" |
| PulseAudio | Yes | No |

It uses `pactl` and `paplay` (package `pulseaudio-utils`, or `libpulse` on Arch) and PipeWire's own tools. `espeak-ng` is optional and says each speaker's name.

## Controls

| Controller | Keyboard | What it does |
|---|---|---|
| D-pad left/right | Left/Right | Choose a speaker |
| D-pad up/down | Up/Down | Change its distance |
| L1 / R1 | - / + | Turn it down / back up |
| A | Enter | Test this speaker |
| X | Space | Test them all (or stop) |
| Y | T | Tuning on or off |
| L3 | N | Speaker connected or not |
| Menu | F | Choose the output format |
| View | U | Metres or feet |
| R3 | R | Reset distances and levels |
| B | Esc | Exit |

Tuning keeps working after you close the app and after a reboot, until you turn it off. Settings are saved separately for each output.

## Command line

```sh
speaker-tuner --info
speaker-tuner --play all
speaker-tuner --set rear-left=1.5,-3 --set rear-right=1.8 --on   # metres, dB
speaker-tuner --connected front-center=no
speaker-tuner --off
```

## How tuning works

The app runs a small PipeWire filter as a user service. Each channel is delayed by `(farthest distance - its distance) / 343 m/s`, then turned down by its level setting. With WirePlumber 0.5 or newer it's a "smart filter", so it sits in front of your normal output without replacing it: your default device and volume control stay the same, and it runs before any other smart filter you have. On older versions it's a separate output that becomes the default while tuning is on.

## Limits

- **Use one or the other.** Many receivers have their own speaker distance settings. Setting both delays everything twice.
- **It can't create surround.** If a game only sends stereo, the other speakers stay silent.
- **Uncompressed sound only.** Dolby or DTS passed straight through to a receiver isn't tuned.
- **Tuning can't cause clipping:** levels only go down. With speakers marked not connected, everything gets quieter to make room for the added sound.
- **Up to 8 channels.**
- **No room correction.** It doesn't use a microphone or change the EQ.
- The subwoofer's test tone is 50 Hz, which small speakers may not play.

## What's been tested

Delays, levels, live changes and missing speakers were measured on virtual 5.1 outputs and matched the settings on:

- SteamOS 3.9, PipeWire 1.6.8, WirePlumber 0.5.18
- Debian 13, PipeWire 1.4.2, WirePlumber 0.5.8, also together with another smart filter
- Debian 12, PipeWire 0.3.65, WirePlumber 0.4.13

Debian ran in containers. Other distros haven't been tried yet, and neither has tuning on real speakers. Reports are welcome.

## Build

`cargo build --release`, or `./build.sh` for a file that also runs on older distros.

## Uninstall

```sh
~/.local/bin/speaker-tuner --uninstall
```

## License

MIT. The bundled Noto Sans fonts are under the [SIL Open Font License](assets/NotoSans-LICENSE.txt).
