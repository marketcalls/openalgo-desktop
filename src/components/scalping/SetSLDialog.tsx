/**
 * SetSLDialog — configure a leg's stop-loss and optional auto-trailing.
 * Configure a leg's stop-loss: initial stop-loss + trailing step + enable toggle + target.
 */
import { useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { KeyValueList } from '@/components/ui/key-value-list'
import { Label } from '@/components/ui/label'
import type { SLState, StopToSave } from '@/hooks/useTrailingSL'
import { priceDecimals } from '@/lib/scalpingPrice'
import { isStopPrice } from '@/lib/scalpingRows'
import { cn } from '@/lib/utils'
import type { ScalpingAction, ScalpingProduct, SelectedLeg } from '@/types/scalping'

// A sheet from the bottom edge on a phone, a 440 dialog above it.
const SHEET =
  'sm:max-w-[440px] max-md:top-auto max-md:bottom-0 max-md:left-0 max-md:max-h-[90dvh] max-md:max-w-none max-md:translate-x-0 max-md:translate-y-0 max-md:overflow-y-auto max-md:rounded-b-none max-md:p-4 max-md:pb-[calc(1rem+env(safe-area-inset-bottom))]'
// Prices are figures: mono and right-aligned, touch height on a phone.
const FIGURE_INPUT = 'h-11 text-right font-mono md:h-9'
const FOOTER_BUTTON = 'max-md:h-11 max-md:text-base'

interface SetSLDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  leg: SelectedLeg | null
  product: ScalpingProduct
  side: ScalpingAction
  /** Undefined when the broker gave no average price. */
  entryPrice: number | undefined
  quantity: number
  ltp?: number
  existing?: SLState
  // Desktop change (UI-02): the dialog stays open until the save or the
  // removal is acknowledged; `false` means it failed and the trader was told.
  onSave: (sl: StopToSave) => Promise<boolean>
  onClear?: () => Promise<boolean>
}

type StopSettings = Pick<SLState, 'side' | 'initialSl' | 'trailingEnabled' | 'trailingStep'>

/** Desktop: what makes the stop itself, without the target and the level it has trailed to. */
function stopOf(sl: StopSettings): string {
  return [sl.side, sl.initialSl, sl.trailingEnabled, sl.trailingStep].join()
}

/**
 * Desktop: what the trader set, without what moves by itself. Each trail and
 * each read of the stops makes a new object, and the fields must not lose what
 * is being changed because of it.
 */
function settingsOf(sl: SLState | undefined): string {
  return sl ? `${stopOf(sl)},${sl.target}` : ''
}

export function SetSLDialog({
  open,
  onOpenChange,
  leg,
  product,
  side,
  entryPrice,
  quantity,
  ltp,
  existing,
  onSave,
  onClear,
}: SetSLDialogProps) {
  const [stoploss, setStoploss] = useState('')
  const [trailingEnabled, setTrailingEnabled] = useState(false)
  const [trailingStep, setTrailingStep] = useState('')
  const [targetPrice, setTargetPrice] = useState('')
  const [saving, setSaving] = useState(false)
  const stopField = useRef<HTMLInputElement>(null)
  const [stopUnreadable, setStopUnreadable] = useState(false)

  // Seed fields when the dialog opens, and again if the stop it was opened
  // for changes while it is open. Done during render, against the inputs the
  // fields were last seeded from, so the dialog never paints one frame of the
  // previous leg's values the way an effect would.
  const settings = settingsOf(existing)
  // Desktop: with only a target OpenAlgo keeps a stop no price reaches. That is
  // no stop-loss to show: the field stays empty.
  const hasStop = existing !== undefined && isStopPrice(existing.initialSl)
  const [seededFrom, setSeededFrom] = useState({ open: false, settings })
  if (open !== seededFrom.open || settings !== seededFrom.settings) {
    setSeededFrom({ open, settings })
    if (open) {
      setStopUnreadable(false)
      setStoploss(hasStop ? String(existing.initialSl) : '')
      setTrailingEnabled(existing ? existing.trailingEnabled : false)
      setTrailingStep(existing?.trailingStep ? String(existing.trailingStep) : '')
      setTargetPrice(existing?.target ? String(existing.target) : '')
    }
  }

  // Currency derivatives (CDS/BCD) display to 4 decimals; everything else to 2.
  const decimals = priceDecimals(leg?.exchange)

  // Reference price for validating stop direction: prefer live LTP, else entry.
  const slNum = Number(stoploss)
  const refPrice = ltp != null && ltp > 0 ? ltp : (entryPrice ?? 0)
  let directionError = ''
  if (Number.isFinite(slNum) && slNum > 0 && refPrice > 0) {
    if (side === 'BUY' && slNum >= refPrice) {
      directionError = `Long (BUY): stop-loss must be below ${refPrice.toFixed(decimals)}`
    } else if (side === 'SELL' && slNum <= refPrice) {
      directionError = `Short (SELL): stop-loss must be above ${refPrice.toFixed(decimals)}`
    }
  }

  // Target must be on the PROFIT side, or it would trigger an immediate exit.
  const tgtNum = Number(targetPrice)
  let targetError = ''
  if (Number.isFinite(tgtNum) && tgtNum > 0 && refPrice > 0) {
    if (side === 'BUY' && tgtNum <= refPrice) {
      targetError = `Long (BUY): target must be above ${refPrice.toFixed(decimals)}`
    } else if (side === 'SELL' && tgtNum >= refPrice) {
      targetError = `Short (SELL): target must be below ${refPrice.toFixed(decimals)}`
    }
  }

  // Trailing enabled with a non-positive step would appear active but never move.
  const stepNum = Number(trailingStep)
  const trailingError =
    trailingEnabled && !(Number.isFinite(stepNum) && stepNum > 0)
      ? 'Trailing step must be greater than 0'
      : ''

  // Desktop: with the stop itself unchanged OpenAlgo keeps the level it has
  // trailed to (the one shown here can be a moment old). A changed one starts
  // from the price in the field, which is the one a stop was first set at. The
  // stop that no price reaches is for the side held now, whatever the row was.
  const isTargetAlone = stoploss === '' && !trailingEnabled && Number.isFinite(tgtNum) && tgtNum > 0
  const noStop = side === 'BUY' ? 0 : Number.MAX_SAFE_INTEGER
  const step = Number(trailingStep)
  const stop: StopSettings = {
    side,
    initialSl: stoploss === '' ? noStop : slNum,
    trailingEnabled,
    trailingStep: Number.isFinite(step) && step > 0 ? step : 0,
  }
  const isSameStop = existing !== undefined && stopOf(stop) === stopOf(existing)
  const isOwnRow = existing?.side === side
  const trailedTo =
    isOwnRow && existing.currentSl !== existing.initialSl
      ? existing.currentSl.toFixed(decimals)
      : null
  const hasOnlyTarget = isOwnRow && !hasStop && trailedTo === null && existing.target > 0
  const goesBack = trailedTo !== null && !isSameStop && hasStop && slNum === existing?.initialSl

  // Desktop: an entry of 0 would start trailing a long at once.
  const entry = [entryPrice, ltp, existing?.entry].find((price) => price != null && price > 0)

  const handleSave = async () => {
    if (!leg || entry === undefined) return
    // What is no number is read as an empty field, and would be no stop-loss.
    const isUnreadable = stopField.current?.validity.badInput === true
    setStopUnreadable(isUnreadable)
    if (isUnreadable) return
    if (!isTargetAlone && (!Number.isFinite(slNum) || slNum <= 0)) return
    if (quantity <= 0) return
    // Block wrong-side stop/target (immediate exit) and an inert trailing config.
    if (directionError || targetError || trailingError) return
    const tgt = Number(targetPrice)
    const trail = isSameStop
      ? {}
      : { highestPrice: entry, lowestPrice: entry, currentSl: stop.initialSl }
    setSaving(true)
    // Reset in finally: a save that throws must not leave Save disabled.
    let saved = false
    try {
      saved = await onSave({
        symbol: leg.symbol,
        exchange: leg.exchange,
        product,
        entry,
        quantity,
        ...stop,
        ...trail,
        target: Number.isFinite(tgt) && tgt > 0 ? tgt : 0,
        active: true,
      })
    } finally {
      setSaving(false)
    }
    if (saved) onOpenChange(false)
  }

  const fieldError = (error: string | boolean) =>
    error ? 'border-loss focus-visible:border-loss focus-visible:ring-loss/30' : undefined

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className={SHEET}>
        <span
          aria-hidden="true"
          className="mx-auto -mt-1 h-1 w-9 rounded-full bg-line-strong md:hidden"
        />
        <DialogHeader>
          <DialogTitle>
            SL · Target · Trailing —{' '}
            <span className="inline-block max-w-full font-mono font-medium break-all">
              {leg?.symbol ?? ''}
            </span>
          </DialogTitle>
        </DialogHeader>

        <div className="flex flex-col gap-4">
          <KeyValueList
            columns={2}
            items={[
              { label: 'Entry', value: entryPrice?.toFixed(decimals) },
              { label: 'LTP', value: ltp != null ? ltp.toFixed(decimals) : undefined },
              { label: 'Side', value: side, tone: side === 'BUY' ? 'buy' : 'sell' },
              { label: 'Qty', value: quantity },
            ]}
          />

          {quantity <= 0 && (
            <p className="text-xs leading-4 text-loss">
              No quantity for this leg yet — open a position (or wait for chain data) before setting
              a stop-loss.
            </p>
          )}

          {quantity > 0 && entry === undefined && (
            <p className="text-xs leading-4 text-loss">
              No price is known for this leg yet. Wait for one before setting a stop-loss.
            </p>
          )}

          <div className="flex flex-col gap-1.5">
            <Label htmlFor="sl-price">Stop-loss price</Label>
            <Input
              ref={stopField}
              id="sl-price"
              type="number"
              inputMode="decimal"
              value={stoploss}
              onChange={(e) => setStoploss(e.target.value)}
              placeholder="e.g. 270"
              className={cn(FIGURE_INPUT, fieldError(stopUnreadable || directionError))}
            />
            {directionError && <p className="text-xs leading-4 text-loss">{directionError}</p>}
            {stopUnreadable && (
              <p role="alert" className="text-xs leading-4 text-loss">
                Enter the stop-loss as a number, or empty the field.
              </p>
            )}
            {hasOnlyTarget && stoploss === '' && (
              <p className="text-xs leading-4 text-text-2">Only a target is set, no stop-loss.</p>
            )}
            {isTargetAlone && isOwnRow && hasStop && (
              <p role="alert" className="text-xs leading-4 text-foreground">
                Saving removes the stop-loss. A target alone does not protect the position.
              </p>
            )}
            {trailedTo !== null && isSameStop && (
              <p className="text-xs leading-4 text-text-2">
                It has trailed to {trailedTo} and stays there when you change only the target.
              </p>
            )}
            {goesBack && (
              <p role="alert" className="text-xs leading-4 text-foreground">
                Saving puts the stop-loss back from {trailedTo} to {slNum.toFixed(decimals)}, the
                price it was first set at
                {trailingEnabled && ', and it trails again from the next price'}. To keep it at{' '}
                {trailedTo}, enter {trailedTo} as the stop-loss price.
              </p>
            )}
          </div>

          <label className="flex min-h-11 items-center gap-2 md:min-h-0">
            <Checkbox
              checked={trailingEnabled}
              onCheckedChange={(v) => setTrailingEnabled(v === true)}
              className="max-md:size-5"
            />
            <span className="text-base md:text-sm">Enable trailing stop-loss</span>
          </label>

          {trailingEnabled && (
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="sl-step">Trailing step</Label>
              <Input
                id="sl-step"
                type="number"
                inputMode="decimal"
                value={trailingStep}
                onChange={(e) => setTrailingStep(e.target.value)}
                placeholder="e.g. 2"
                className={cn(FIGURE_INPUT, fieldError(trailingError))}
              />
              <p className="text-xs leading-4 text-text-2">
                Trailing starts only once price is ≥1 in profit; the stop only moves in your favor.
              </p>
              {trailingError && <p className="text-xs leading-4 text-loss">{trailingError}</p>}
            </div>
          )}

          <div className="flex flex-col gap-1.5">
            <Label htmlFor="sl-target">Target price (optional)</Label>
            <Input
              id="sl-target"
              type="number"
              inputMode="decimal"
              value={targetPrice}
              onChange={(e) => setTargetPrice(e.target.value)}
              placeholder={side === 'BUY' ? 'above entry' : 'below entry'}
              className={cn(FIGURE_INPUT, fieldError(targetError))}
            />
            {targetError && <p className="text-xs leading-4 text-loss">{targetError}</p>}
          </div>
        </div>

        <DialogFooter className="-mx-5 gap-2 border-t border-line px-5 pt-4 max-md:-mx-4 max-md:px-4">
          {existing && onClear && (
            <Button
              variant="danger-outline"
              className={FOOTER_BUTTON}
              disabled={saving}
              onClick={async () => {
                setSaving(true)
                let cleared = false
                try {
                  cleared = await onClear()
                } finally {
                  setSaving(false)
                }
                if (cleared) onOpenChange(false)
              }}
            >
              Clear SL
            </Button>
          )}
          <Button variant="outline" className={FOOTER_BUTTON} onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button
            className={FOOTER_BUTTON}
            onClick={handleSave}
            disabled={
              saving ||
              quantity <= 0 ||
              entry === undefined ||
              (!stoploss && !isTargetAlone) ||
              !!directionError ||
              !!targetError ||
              !!trailingError
            }
          >
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
