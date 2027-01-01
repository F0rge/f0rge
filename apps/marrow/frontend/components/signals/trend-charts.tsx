import { Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts'
import type { SignalsTrendSeries } from '@/lib/api/types/signals'
import { shortDay } from '@/lib/signals/calendar'
import { SignalsChartTooltip, chartAxisTick } from './chart-tooltip'

function point({ cx, cy }: { cx?: number; cy?: number }) {
  if (cx == null || cy == null) return <g />
  return <rect x={cx - 2.5} y={cy - 2.5} width={5} height={5} fill="var(--blue)" stroke="var(--panel)" />
}

export function TrendSparkline({ points }: { points: SignalsTrendSeries['points'] }) {
  const data = points.slice(-30)
  if (!data.some((p) => p.value !== null))
    return (
      <div className="flex h-12 items-center text-sm text-muted-foreground">No readings in the last 30 days</div>
    )
  return (
    <ResponsiveContainer width="100%" height={50}>
      <LineChart data={data} accessibilityLayer={false}>
        <Line
          type="linear"
          dataKey="value"
          stroke="var(--blue)"
          strokeWidth={1.6}
          dot={point}
          connectNulls={false}
          isAnimationActive={false}
        />
      </LineChart>
    </ResponsiveContainer>
  )
}

export function TrendFullChart({ series }: { series: SignalsTrendSeries }) {
  const data = series.points.map((p) => ({ ...p, date: shortDay(p.date) }))
  return (
    <ResponsiveContainer width="100%" height={215}>
      <LineChart data={data} margin={{ top: 8, right: 12, left: 0, bottom: 0 }}>
        <XAxis dataKey="date" tick={chartAxisTick} interval="preserveStartEnd" minTickGap={20} />
        <YAxis tick={chartAxisTick} width={42} />
        <Tooltip content={<SignalsChartTooltip />} />
        <Line
          type="linear"
          dataKey="value"
          stroke="var(--blue)"
          strokeWidth={1.8}
          dot={point}
          connectNulls={false}
          isAnimationActive={false}
          name="Value"
        />
        <Line
          type="linear"
          dataKey="rolling_avg_7"
          stroke="var(--sub)"
          strokeWidth={1.5}
          dot={false}
          connectNulls={false}
          strokeDasharray="4 3"
          isAnimationActive={false}
          name="7-day average"
        />
      </LineChart>
    </ResponsiveContainer>
  )
}
