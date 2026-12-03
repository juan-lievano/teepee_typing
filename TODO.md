# To do

Ideas not started. Dates are when the idea was written down.

## True press times for home-row keys (2026-12-02)

A home-row letter or space reaches teepee only once kanata has decided it is a
tap, so gaps into and out of those keys are blurred (`stats.py` subtracts one
average delay). Idea: kanata announces the press over its TCP server and teepee,
listening during a drill, stamps it with the drill's own clock.

- Checked: kanata 1.12.0 accepts `(multi (push-msg "hma") (tap-hold-tap-keys …))`
  on all 17 letter keys and both space keys (`kanata --check`).
- Not checked: that the message leaves at the press and not when the tap is
  decided. The test, which needs sudo:

      python3 experiments/kanata_press/make_cfg.py ~/.config/kanata/kanata.kbd /tmp/test.kbd
      sudo brew services stop kanata
      sudo kanata --no-wait --port 7070 --cfg /tmp/test.kbd
      python3 experiments/kanata_press/listen.py      # in another terminal; type
      sudo brew services start kanata                 # when done

  Home-row letters should print `announced ~90 ms earlier` (the key's hold
  time) and other letters `no announcement`. About 0 ms means the idea is dead.
- If it works: teepee connects to the port when a drill starts and stores the
  press time beside each keystroke; the service gets `--port`; the real config
  gets the `push-msg` wrappers.
- Laptop keyboard only. The Voyager's firmware does its own tap-hold and kanata
  never sees it.
- Lines typed before this exists keep their blurred timing; a per-key delay
  measured afterwards can only narrow it.

## Log everything typed, all day (2026-12-02)

`kanata --debug` logs every key with a time to 0.1 ms: true press and release
times, hold lengths, real-world bigrams, mod misfires. Costs: roughly 1 KB a
key (unmeasured), no record of which app, and everything typed sits in a plain
file. Try one session and read the lines before leaving it on.

## Trim kanata's log (2026-12-02)

`/opt/homebrew/var/log/kanata.log` was 157 MB on 2026-12-02, grown since
2026-07-26: a driver status line every few seconds and the whole layer printed
at each layer change. `log-layer-changes no` in `defcfg` stops the second;
the file needs rotation either way.

## Weak spots from the book (2026-12-02)

`teepee lit` records every key, so the book is data for aimed practice later.

- Missed bigrams are fair to rank now; count only the first wrong key of a run.
- Slow bigrams wait on true press times (above). Until then only stretches
  between two keys that are not tap-hold, and a bigram against its own past,
  are fair.
- Drill the words that hold the weak bigrams, not bare n-grams (`notes.md`).
- Possible: the words missed in a chapter, drilled at its end.

## Prepare the other books again (2026-12-02)

dante, iliad, pride and quijote still have the short clause lines, no chapters,
and the lines the old filter dropped. `teepee book …` again keeps the place.
In verse a lone line that is not a canto heading is still dropped.
