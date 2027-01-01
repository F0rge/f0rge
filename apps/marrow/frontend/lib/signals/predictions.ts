import type { Comparison, Observation } from './patterns'

// Ridge logistic regression, with a bias term and centered binary predictors.
// Predictors refer to preceding periods. Entry time may be retrospective. Missing prior outcomes get a separate indicator.
// One model adds the chosen factor; the comparator uses identical dates and context.
const logistic = (x: number) => 1 / (1 + Math.exp(-Math.max(-30, Math.min(x, 30))))
const dot = (a: number[], b: number[]) => a.reduce((s, v, i) => s + v * b[i], 0)
function features(o: Observation, add: boolean) {
  return [
    1,
    o.weekend ? 0.5 : -0.5,
    o.prior === undefined ? 0 : o.prior ? 0.5 : -0.5,
    o.prior === undefined ? 1 : 0,
    o.position / 28,
    ...(add ? [o.exposed ? 0.5 : -0.5] : []),
  ]
}
function solve(matrix: number[][], rhs: number[]) {
  const a = matrix.map((row, i) => [...row, rhs[i]])
  for (let i = 0; i < rhs.length; i++) {
    const pivot = a[i][i]
    for (let k = i; k <= rhs.length; k++) a[i][k] /= pivot
    for (let j = 0; j < rhs.length; j++) {
      if (j === i) continue
      const factor = a[j][i]
      for (let k = i; k <= rhs.length; k++) a[j][k] -= factor * a[i][k]
    }
  }
  return a.map((row) => row[rhs.length])
}
function fit(rows: Observation[], add: boolean) {
  const design = rows.map((o) => features(o, add))
  const weights = design[0].map(() => 0)
  const penalty = weights.map((_, j) => (j === 0 ? 0.35 : j === 4 ? 4 : 1.6))
  for (let step = 0; step < 12; step++) {
    const grad = weights.map((w, j) => -w * penalty[j])
    const info = weights.map((_, j) => weights.map((__, k) => (k === j ? penalty[j] : 0)))
    design.forEach((x, i) => {
      const p = logistic(dot(weights, x))
      for (let j = 0; j < x.length; j++) {
        grad[j] += x[j] * (Number(rows[i].hit) - p)
        for (let k = 0; k < x.length; k++) info[j][k] += x[j] * x[k] * p * (1 - p)
      }
    })
    const update = solve(info, grad)
    update.forEach((change, i) => (weights[i] += change))
    if (Math.max(...update.map(Math.abs)) < 1e-7) break
  }
  return (o: Observation) => logistic(dot(weights, features(o, add)))
}
export function checkPrediction(rows: Observation[]) {
  const predictions: { day: string; baseline: number; model: number; hit: boolean }[] = []
  for (let i = 8; i < rows.length; i++) {
    const train = rows.slice(0, i)
    if (
      [false, true].some((v) => train.filter((r) => r.exposed === v).length < 2 || !train.some((r) => r.hit === v))
    )
      continue
    const next = rows[i]
    predictions.push({
      day: next.day,
      baseline: fit(train, false)(next),
      model: fit(train, true)(next),
      hit: next.hit,
    })
  }
  if (!predictions.length) return { predictions, gain: null, baseline: null, model: null }
  const error = (model: 'baseline' | 'model') =>
    predictions.reduce((s, row) => s + (row[model] - Number(row.hit)) ** 2, 0) / predictions.length
  const baseline = error('baseline'),
    model = error('model')
  return { predictions, baseline, model, gain: baseline - model }
}
export function checks(c: Comparison) {
  const { predictions, baseline, model, gain } = checkPrediction(c.rows)
  const low = Math.min(c.yes.items.length, c.no.items.length)
  const diverse = [true, false].every((v) => predictions.some((p) => p.hit === v))
  const valid = predictions.length >= 8 && low >= 4 && diverse && c.changes >= 3
  // Compare whole calendar blocks with no future outcomes in the training window.
  // Any single unusually favourable week must be dispensable.
  const blocks = new Map<number, number[]>()
  const byDay = new Map(c.rows.map((o) => [o.day, o]))
  for (const p of predictions) {
    const row = byDay.get(p.day)!
    const week = Math.floor((row.position - 8) / 7)
    const group = blocks.get(week) || []
    group.push((p.baseline - Number(p.hit)) ** 2 - (p.model - Number(p.hit)) ** 2)
    blocks.set(week, group)
  }
  const parts = [...blocks.values()]
  const improving = parts.filter((b) => b.length >= 4 && b.reduce((a, b) => a + b, 0) > 0).length
  const repeats =
    improving >= 2 &&
    parts.every((_, i) => {
      const rest = parts.filter((__, k) => i !== k).flat()
      return rest.length >= 4 && rest.reduce((a, b) => a + b, 0) / rest.length > 0.005
    })
  const candidate = valid && gain !== null && gain > 0.01
  const better = candidate && repeats && c.robust
  const inconclusive = !valid || !c.robust
  const exceptions =
    c.diff === null || c.diff === 0
      ? []
      : c.rows.filter((r) => (c.diff! > 0 ? r.exposed !== r.hit : r.exposed === r.hit))
  return {
    predictions,
    baseline,
    model,
    gain,
    valid,
    candidate,
    better,
    inconclusive,
    exceptions,
    low,
    repeats,
    improving,
  }
}
