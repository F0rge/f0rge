import { useState, useRef, type CSSProperties } from 'react'
import Link from 'next/link'
import { ArrowRight, Info, RotateCcw } from 'lucide-react'
import { Button, Card, cn } from '@f0rge/ui'
import { displayDay, reading } from '@/lib/checkin/week'
import { textureImage, textures, usePresentation } from '@/components/layout/daybook-preferences'
import { WeekPlot } from './week-plot'
import type { JournalWeek } from './use-week'

interface StripProps {
  active: number
  ratings: (number | undefined)[]
}

// Sixteen strips sample the centre of each pixel column of the plate.
// Blend adjacent ratings near the edges. An unrated day is always stationary.
function PixelBand({ active, ratings }: StripProps) {
  const [opening] = useState(ratings)
  return Array.from({ length: 16 }, (_, column) => {
    const x = ((column + 0.5) * 7) / 16
    const day = Math.floor(x)
    const rating = ratings[day]
    const distance = x - day - 0.5
    const next = ratings[day + Math.sign(distance)]
    const mix = Math.max(0, Math.abs(distance) - 0.18)
    const level = rating === undefined ? 2 : rating + ((next ?? rating) - rating) * mix
    const style = {
      backgroundPositionX: ((2 * column + 0.5) * 100) / 31 + '%',
      '--offset': (2 - level) * 3.25 + '%',
      '--accent-shift': (level < 2 ? 4 : level > 2 ? -4 : -2) + '%',
      '--delay': column * 0.105 + 's',
    } as CSSProperties
    return (
      <span
        key={column}
        data-trace={opening[day] !== undefined || undefined}
        data-peek={(day === active && rating !== undefined) || undefined}
        style={style}
      />
    )
  })
}

export function DatePanel({ week }: { week: JournalWeek }) {
  const { texture, reduced } = usePresentation()
  const [help, setHelp] = useState(false)
  const [replay, setReplay] = useState(0)
  const [active, setActive] = useState(-1)
  const info = useRef<HTMLButtonElement>(null)
  const { date, today, days } = week
  const pixel = textures[texture] === 'Pixel'
  const ratings = week.values.map((v) => {
    const score = reading(v, 'overall')
    return score ? score.fraction * 4 : undefined
  })
  function close() {
    setHelp(false)
    info.current?.focus({ preventScroll: true })
  }
  return (
    <aside className="date-column">
      <Card
        className={cn('date-print', texture % 2 === 0 && 'print-dark')}
        onKeyDown={(e) => {
          if (help && e.key === 'Escape') close()
        }}
      >
        <div className="print-art" data-art={textures[texture]} aria-hidden>
          <span style={{ backgroundImage: textureImage(texture) }}>
            {pixel && (
              <PixelBand
                key={week.end + '-' + replay + '-' + week.loading}
                ratings={ratings}
                active={active}
              />
            )}
          </span>
        </div>
        <div className="print-title">
          <h1>
            <span>{displayDay(date, { weekday: 'long' })}</span>{' '}
            <span>{displayDay(date, { day: 'numeric', month: 'long' })}</span>
          </h1>
          {pixel && (
            <Button
              variant="ghost"
              ref={info}
              className="pixel-about"
              aria-label="About the Pixel artwork"
              aria-expanded={help}
              aria-controls="pixel-key"
              onClick={() => setHelp(!help)}
            >
              <Info />
            </Button>
          )}
        </div>
        {pixel && (
          <div className="pixel-key" id="pixel-key" hidden={!help}>
            <span>
              {displayDay(days[0], { day: 'numeric', month: 'short' })} –{' '}
              {displayDay(days[6], { day: 'numeric', month: 'short' })}, left to right. Higher wellbeing lifts
              the band. Unrated days stay still.
            </span>
            {!reduced && ratings.some((v) => v !== undefined) && (
              <Button
                variant="ghost"
                aria-label="Replay the week"
                title="Replay the week"
                onClick={() => {
                  setActive(-1)
                  setReplay(replay + 1)
                  close()
                }}
              >
                <RotateCcw />
              </Button>
            )}
          </div>
        )}
        <WeekPlot week={week} onRead={setActive} />
      </Card>
      {date !== today && (
        <Link href="/checkin" className="today-return">
          Back to today <ArrowRight size={15} />
        </Link>
      )}
    </aside>
  )
}
