# VWAP backtest

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Made by `nifty-terminal vwap-test` from the saved days in replays/ (5-minute future candles; 15-minute option candles with real volume on the recent days). Read by the VWAP view (W).

## NIFTY (56 days)

Side of VWAP at 10:00 → rest of the day: {"avg":69.2,"n":56,"win":0.732}

| TF | rule | +30 min | +60 min |
|---|---|---|---|
| 5m | pullback | {"avg":-6.2,"n":271,"win":0.417} | {"avg":-3.7,"n":242,"win":0.479} |
| 5m | fade | {"avg":-6.5,"n":293,"win":0.464} | {"avg":-3.5,"n":282,"win":0.493} |
| 5m | cross | {"avg":-4.0,"n":86,"win":0.407} | {"avg":-5.0,"n":75,"win":0.453} |
| 15m | pullback | {"avg":0.0,"n":216,"win":0.491} | {"avg":3.4,"n":198,"win":0.52} |
| 15m | fade | {"avg":-6.9,"n":85,"win":0.482} | {"avg":-3.5,"n":82,"win":0.512} |
| 15m | cross | {"avg":-0.9,"n":93,"win":0.452} | {"avg":-0.5,"n":82,"win":0.512} |
| 30m | pullback | {"avg":-2.8,"n":112,"win":0.509} | {"avg":-1.5,"n":112,"win":0.536} |
| 30m | fade | {"avg":-1.0,"n":37,"win":0.486} | {"avg":4.5,"n":37,"win":0.595} |
| 30m | cross | {"avg":-0.7,"n":55,"win":0.382} | {"avg":2.0,"n":55,"win":0.455} |

Which line to trust (side at 10:00, 11:00, 12:00, 13:00, 14:00 → the close; win = went that way):

| line | result |
|---|---|
| today's VWAP (resets 09:15) | {"avg":27.9,"n":275,"win":0.582} |
| yesterday's final VWAP | {"avg":35.9,"n":275,"win":0.622} |
| yesterday's close | {"avg":27.4,"n":275,"win":0.6} |
| 5-day VWAP (no reset) | {"avg":11.7,"n":275,"win":0.52} |
| today's + yesterday's VWAP agree | {"avg":41.4,"n":212,"win":0.632} |
| they disagree, follow today's | {"avg":-17.6,"n":63,"win":0.413} |
| they disagree, follow yesterday's | {"avg":17.6,"n":63,"win":0.587} |

## BANKNIFTY (46 days)

Side of VWAP at 10:00 → rest of the day: {"avg":150.3,"n":46,"win":0.609}

| TF | rule | +30 min | +60 min |
|---|---|---|---|
| 5m | pullback | {"avg":6.3,"n":221,"win":0.534} | {"avg":-0.7,"n":198,"win":0.485} |
| 5m | fade | {"avg":-21.8,"n":194,"win":0.433} | {"avg":-15.2,"n":194,"win":0.49} |
| 5m | cross | {"avg":-0.7,"n":81,"win":0.444} | {"avg":4.9,"n":74,"win":0.486} |
| 15m | pullback | {"avg":3.4,"n":181,"win":0.525} | {"avg":1.6,"n":162,"win":0.481} |
| 15m | fade | {"avg":-22.5,"n":58,"win":0.466} | {"avg":-12.8,"n":58,"win":0.5} |
| 15m | cross | {"avg":-2.9,"n":86,"win":0.419} | {"avg":16.2,"n":80,"win":0.488} |
| 30m | pullback | {"avg":0.7,"n":95,"win":0.526} | {"avg":20.0,"n":95,"win":0.547} |
| 30m | fade | {"avg":8.5,"n":26,"win":0.538} | {"avg":19.2,"n":26,"win":0.538} |
| 30m | cross | {"avg":-16.3,"n":44,"win":0.341} | {"avg":-2.2,"n":44,"win":0.432} |

Which line to trust (side at 10:00, 11:00, 12:00, 13:00, 14:00 → the close; win = went that way):

| line | result |
|---|---|
| today's VWAP (resets 09:15) | {"avg":45.4,"n":225,"win":0.493} |
| yesterday's final VWAP | {"avg":52.8,"n":225,"win":0.542} |
| yesterday's close | {"avg":17.5,"n":225,"win":0.48} |
| 5-day VWAP (no reset) | {"avg":31.8,"n":225,"win":0.502} |
| today's + yesterday's VWAP agree | {"avg":68.2,"n":162,"win":0.525} |
| they disagree, follow today's | {"avg":-13.3,"n":63,"win":0.413} |
| they disagree, follow yesterday's | {"avg":13.3,"n":63,"win":0.587} |

## SENSEX (46 days)

Side of VWAP at 10:00 → rest of the day: {"avg":198.7,"n":46,"win":0.696}

| TF | rule | +30 min | +60 min |
|---|---|---|---|
| 5m | pullback | {"avg":-12.6,"n":167,"win":0.431} | {"avg":-4.4,"n":146,"win":0.486} |
| 5m | fade | {"avg":-34.7,"n":243,"win":0.395} | {"avg":-39.0,"n":233,"win":0.421} |
| 5m | cross | {"avg":-9.8,"n":78,"win":0.385} | {"avg":-25.9,"n":69,"win":0.348} |
| 15m | pullback | {"avg":1.0,"n":111,"win":0.459} | {"avg":21.6,"n":100,"win":0.52} |
| 15m | fade | {"avg":-64.7,"n":75,"win":0.307} | {"avg":-83.5,"n":72,"win":0.306} |
| 15m | cross | {"avg":-34.2,"n":86,"win":0.384} | {"avg":-39.9,"n":75,"win":0.4} |
| 30m | pullback | {"avg":8.0,"n":60,"win":0.533} | {"avg":32.2,"n":60,"win":0.567} |
| 30m | fade | {"avg":-51.7,"n":33,"win":0.303} | {"avg":-65.2,"n":33,"win":0.394} |
| 30m | cross | {"avg":-36.7,"n":46,"win":0.304} | {"avg":-35.8,"n":46,"win":0.348} |

Which line to trust (side at 10:00, 11:00, 12:00, 13:00, 14:00 → the close; win = went that way):

| line | result |
|---|---|
| today's VWAP (resets 09:15) | {"avg":80.3,"n":225,"win":0.56} |
| yesterday's final VWAP | {"avg":93.8,"n":225,"win":0.618} |
| yesterday's close | {"avg":86.7,"n":225,"win":0.573} |
| 5-day VWAP (no reset) | {"avg":21.2,"n":225,"win":0.533} |
| today's + yesterday's VWAP agree | {"avg":120.1,"n":163,"win":0.626} |
| they disagree, follow today's | {"avg":-24.5,"n":62,"win":0.387} |
| they disagree, follow yesterday's | {"avg":24.5,"n":62,"win":0.597} |

## Options vs their own VWAP (37 days, all indices, ATM, 15-min candles)

aligned = CE when the future is above its VWAP, PE when below.

| side | premium vs its VWAP | +30 min | +60 min |
|---|---|---|---|
| aligned | -99..-10% | {"avg":7.5,"n":13,"win":0.462} | {"avg":28.8,"n":11,"win":0.636} |
| aligned | -10..-3% | {"avg":9.2,"n":50,"win":0.6} | {"avg":10.1,"n":50,"win":0.6} |
| aligned | -3..+3% | {"avg":2.0,"n":264,"win":0.549} | {"avg":4.2,"n":260,"win":0.565} |
| aligned | +3..+10% | {"avg":-1.2,"n":242,"win":0.417} | {"avg":-0.9,"n":238,"win":0.433} |
| aligned | +10..+25% | {"avg":-3.3,"n":149,"win":0.362} | {"avg":-4.1,"n":142,"win":0.331} |
| aligned | +25..% | {"avg":4.1,"n":59,"win":0.508} | {"avg":1.5,"n":58,"win":0.483} |
| against | -99..-10% | {"avg":-0.2,"n":313,"win":0.419} | {"avg":-1.1,"n":300,"win":0.407} |
| against | -10..-3% | {"avg":-1.1,"n":324,"win":0.469} | {"avg":-2.2,"n":321,"win":0.43} |
| against | -3..+3% | {"avg":-0.8,"n":136,"win":0.471} | {"avg":-0.8,"n":134,"win":0.433} |
| against | +3..+10% | {"avg":16.7,"n":3,"win":1.0} | {"avg":31.4,"n":3,"win":1.0} |
| against | +10..+25% | {"avg":-3.5,"n":1,"win":0.0} | {"avg":71.7,"n":1,"win":1.0} |
| against | +25..% | {"avg":0.0,"n":0,"win":0.0} | {"avg":0.0,"n":0,"win":0.0} |

Futures results are index points (that index's own points) in the rule's direction. Option results are % change of the premium. Educational only, not investment advice.
