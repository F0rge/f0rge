'use client'

import { LineChart, Line, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts'
import type { TodayCalibrationPoint } from '@/lib/api/types/signals'
import { shortDay } from '@/lib/signals/calendar'
import { SignalsChartTooltip, chartAxisTick } from './chart-tooltip'

interface Props {
  series: TodayCalibrationPoint[]
}

export function CalibrationStrip({ series }: Props) {
  const data = series.map((p) => ({
    date: shortDay(p.date),
    predicted: p.predicted,
    actual: p.actual,
  }))

  if (data.length < 2) {
    return (
      <section aria-label="Calibration: predicted versus logged">
        <h2 className="mb-1 text-sm font-semibold uppercase tracking-wide text-muted-foreground">Calibration</h2>
        <p className="mb-2 text-xs text-muted-foreground">Predicted (dashed) and logged (solid)</p>
        <p className="text-sm text-muted-foreground">Not enough calibration history.</p>
      </section>
    )
  }

  return (
    <section aria-label="Calibration: predicted versus logged">
      <h2 className="mb-1 text-sm font-semibold uppercase tracking-wide text-muted-foreground">Calibration</h2>
      <p className="mb-2 text-xs text-muted-foreground">Predicted (dashed) and logged (solid)</p>
      <div className="rounded-xl bg-card p-3 ring-1 ring-foreground/10">
        <ResponsiveContainer width="100%" height={120}>
          <LineChart data={data} margin={{ top: 4, right: 4, left: 0, bottom: 0 }}>
            <XAxis dataKey="date" tick={chartAxisTick} interval="preserveStartEnd" />
            <YAxis tick={chartAxisTick} />
            <Tooltip content={<SignalsChartTooltip />} />
            <Line
              type="linear"
              isAnimationActive={false}
              dataKey="predicted"
              stroke="var(--sub)"
              strokeDasharray="4 3"
              strokeWidth={1.5}
              dot={false}
              name="Predicted"
            />
            <Line
              type="linear"
              isAnimationActive={false}
              dataKey="actual"
              stroke="var(--blue)"
              strokeWidth={1.5}
              dot={false}
              name="Actual"
              connectNulls={false}
            />
          </LineChart>
        </ResponsiveContainer>
      </div>
    </section>
  )
}
