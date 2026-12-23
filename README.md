# Speaker Tuner

See, test and time-align your speakers on Linux, from the couch, with a controller.

![Speaker Tuner showing a 5.1 layout](docs/screenshot.png)

- **Test:** plays a short sound through one speaker at a time and lights it up on a map of the room. The layout follows your output: stereo, 2.1, quad, 5.1, 7.1 and so on.
- **Look:** shows what the computer is really sending (channels, sample rate, channel order, volume) and, over HDMI, what your TV or receiver says it accepts.
- **Tune:** enter how far each speaker is from your seat. Closer speakers are delayed so every sound arrives together. You can also turn individual speakers down.

## Install

```sh
git clone https://github.com/bushibot/speaker-tuner
cd speaker-tuner
./install.sh
```

Everything goes in your home folder; no root needed. On SteamOS, find **Speaker Tuner** in the desktop menu, right-click it and choose **Add to Steam** to get it in Gaming Mode.

**Needs:** PipeWire, WirePlumber 0.5 or newer, `pactl` and `paplay`, Python 3, and GTK 3 with its Python bindings (`python-gobject`, `python-cairo`). `espeak-ng` is optional and says each speaker's name.

## Controls

| Controller | Keyboard | What it does |
|---|---|---|
| D-pad left/right | Left/Right | Choose a speaker |
| D-pad up/down | Up/Down | Change its distance |
| L1 / R1 | - / + | Turn it down / back up |
| A | Enter | Test this speaker |
| X | Space | Test them all (or stop) |
| Y | T | Tuning on or off |
| Menu | F | Next output format your device offers |
| View | U | Metres or feet |
| R3 | R | Reset distances and levels |
| B | Esc | Exit |

Tuning keeps working after you close the app and after a reboot, until you turn it off. Settings are saved separately for each output.

## Command line

```sh
speaker-tuner --info
speaker-tuner --play all
speaker-tuner --set rear-left=1.5,-3 --set rear-right=1.8 --on   # metres, dB
speaker-tuner --off
```

## How tuning works

The app runs a small PipeWire filter as a user service. Each channel is delayed by `(farthest distance - its distance) / 343 m/s`, then turned down by its level setting. It's a WirePlumber "smart filter", so it sits in front of your normal output without replacing it: your default device and volume control stay the same.

## Limits

- **Use one or the other.** Many receivers have their own speaker distance settings. Setting both delays everything twice.
- **It can't create surround.** If a game only sends stereo, the other speakers stay silent.
- **Uncompressed sound only.** Dolby or DTS passed straight through to a receiver isn't tuned.
- **Levels only go down,** so tuning can't cause clipping.
- **No room correction.** It doesn't use a microphone or change the EQ.
- The subwoofer's test tone is 50 Hz, which small speakers may not play.

## What's been tested

SteamOS 3.9 on a Steam Machine with PipeWire 1.6.8 and WirePlumber 0.5.18. Channel delays and levels were measured on a virtual 5.1 output and matched the settings. The stereo and 7.1 screens were checked with virtual outputs, not real speakers. Reports from other setups are welcome.

## Uninstall

```sh
./install.sh --uninstall
```

## License

MIT
