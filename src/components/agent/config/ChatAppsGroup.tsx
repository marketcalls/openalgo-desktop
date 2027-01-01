import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { Link } from 'react-router'
import {
  agentErrorMessage,
  agentQueryKeys,
  type ChatChannel,
  listChannels,
  makePairingCode,
  type PairingCode,
} from '@/api/agent'
import { Button } from '@/components/ui/button'
import { AnswerSwitch, EndButton, type Kind, TradingSwitch } from './ChatAppSwitches'
import { CopyButton } from './CopyButton'
import { SettingsGroup, SettingsItem } from './SettingsList'
import { telegramStatus } from './settingsStatus'
import { useSecondsLeft } from './useSecondsLeft'

export {
  DISCORD_ANSWER_LABEL,
  DISCORD_TRADING_LABEL,
  SLACK_ANSWER_LABEL,
  SLACK_TRADING_LABEL,
  TELEGRAM_ANSWER_LABEL,
  TELEGRAM_TRADING_LABEL,
  WHATSAPP_ANSWER_LABEL,
  WHATSAPP_TRADING_LABEL,
} from './ChatAppSwitches'

/**
 * The chat apps the trader talks to their bots from: Telegram, paired with a
 * one-time code.
 *
 * Desktop: the web's other apps join as they are built.
 */
export function ChatAppsGroup() {
  const [open, setOpen] = useState<Kind | null>(null)
  const listing = useQuery({ queryKey: agentQueryKeys.channels(), queryFn: listChannels })
  const pairedOf = (kind: Kind) =>
    listing.data?.channels.find((channel) => channel.kind === kind) ?? null
  const telegram = pairedOf('telegram')
  const toggle = (kind: Kind) => setOpen((was) => (was === kind ? null : kind))

  return (
    <SettingsGroup
      label="Chat apps"
      footnote="Only the account you pair reaches your bots; messages and button presses from anyone else are ignored. A new OpenAlgo password unpairs every app."
    >
      <SettingsItem
        title="Telegram"
        status={telegramStatus(listing.data, listing.isError)}
        action={telegram ? 'Manage' : 'Pair'}
        open={open === 'telegram'}
        onToggle={() => toggle('telegram')}
      >
        {telegram ? (
          <PairedTelegram channel={telegram} />
        ) : (
          <PairTelegram running={listing.data?.telegram.running ?? false} />
        )}
      </SettingsItem>
    </SettingsGroup>
  )
}

function PairTelegram({ running }: { running: boolean }) {
  const [code, setCode] = useState<PairingCode | null>(null)
  const make = useMutation({
    mutationFn: () => makePairingCode('telegram'),
    onSuccess: setCode,
  })
  const expiresAt = code ? Date.parse(code.expires_at) / 1000 : null
  const left = useSecondsLeft(expiresAt)

  if (!running) {
    return (
      <p className="text-sm text-muted-foreground">
        Start OpenAlgo's Telegram bot on the{' '}
        <Link to="/telegram" className="underline underline-offset-2">
          Telegram page
        </Link>{' '}
        first: the code is sent to it.
      </p>
    )
  }

  const live = code !== null && left !== null && left > 0
  return (
    <div className="space-y-3">
      {live ? (
        <>
          <p className="font-mono text-2xl tracking-widest" data-testid="pairing-code">
            {code.code}
          </p>
          <p className="text-sm text-muted-foreground">
            Send <span className="font-mono text-foreground">/pair {code.code}</span> to{' '}
            {code.bot_username ? `@${code.bot_username}` : "OpenAlgo's Telegram bot"} in a private
            chat. It works once, and expires in {Math.ceil(left / 60)} min.
          </p>
          <CopyButton text={`/pair ${code.code}`} label="Copy the command" />
        </>
      ) : (
        <p className="text-sm text-muted-foreground">
          {code
            ? 'That code expired. Make a new one.'
            : 'Make a one-time code, then send it to the bot from your Telegram account. Your API key is never typed in Telegram.'}
        </p>
      )}
      {live ? null : (
        <Button type="button" size="sm" onClick={() => make.mutate()} disabled={make.isPending}>
          Make a code
        </Button>
      )}
      {make.isError ? (
        <p role="alert" className="text-sm text-loss">
          {agentErrorMessage(make.error, 'Could not make a code')}
        </p>
      ) : null}
    </div>
  )
}

function PairedTelegram({ channel }: { channel: ChatChannel }) {
  return (
    <div className="space-y-3">
      <p className="text-sm text-muted-foreground">
        {channel.label} talks to your bots from its private chat with OpenAlgo's Telegram bot. Send
        /unpair there, or unpair here.
      </p>
      <AnswerSwitch kind="telegram" enabled={channel.enabled} />
      <TradingSwitch kind="telegram" trading={channel.trading} />
      <EndButton kind="telegram" label="Unpair" />
    </div>
  )
}
