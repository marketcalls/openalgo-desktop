import { Info } from 'lucide-react'
import { useId } from 'react'
import type { McpAuthMethod } from '@/api/agentMcp'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import { McpHeaderRows } from './McpHeaderRows'
import { METHOD_LABEL, METHOD_TEXT, type SignInDraft } from './mcpSignInDraft'

/** A small (i) that explains a field in a tooltip. */
export function InfoTip({ text }: { text: string }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          aria-label={text}
          className="inline-flex text-muted-foreground hover:text-foreground"
        >
          <Info className="h-3.5 w-3.5" aria-hidden />
        </button>
      </TooltipTrigger>
      <TooltipContent className="max-w-xs">{text}</TooltipContent>
    </Tooltip>
  )
}

const METHODS: readonly McpAuthMethod[] = ['header', 'none']

/**
 * How a custom connector signs in: the method, and the headers it sends.
 * Values are typed into password fields and never shown again. Desktop: the
 * web also offers a browser sign-in and Auto-connect.
 */
export function McpSignInMethodFields({
  draft,
  update,
  disabled,
  showMethod = true,
  detected,
}: {
  draft: SignInDraft
  update: (patch: Partial<SignInDraft>) => void
  disabled: boolean
  /** False when the method was chosen elsewhere, as on the Configuration tab. */
  showMethod?: boolean
  /** The method the server asked for when OpenAlgo looked at it. */
  detected?: McpAuthMethod
}) {
  const methodId = useId()
  return (
    <div className="space-y-4">
      {showMethod ? (
        <div className="space-y-1">
          <div className="flex items-center gap-1">
            <Label htmlFor={methodId}>Sign-in method</Label>
            <InfoTip text="How OpenAlgo proves who it is to the server." />
          </div>
          <Select
            value={draft.method}
            disabled={disabled}
            onValueChange={(value) => update({ method: value as McpAuthMethod })}
          >
            <SelectTrigger id={methodId} className="w-full">
              <SelectValue>{METHOD_LABEL[draft.method]}</SelectValue>
            </SelectTrigger>
            <SelectContent>
              {METHODS.map((method) => (
                <SelectItem key={method} value={method} textValue={METHOD_LABEL[method]}>
                  <span className="flex flex-col gap-0.5">
                    <span className="flex items-center gap-2">
                      {METHOD_LABEL[method]}
                      {method === detected ? (
                        <span className="rounded bg-muted px-1.5 text-xs text-muted-foreground">
                          Detected
                        </span>
                      ) : null}
                    </span>
                    <span className="text-xs text-muted-foreground">{METHOD_TEXT[method]}</span>
                  </span>
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      ) : null}

      <div className="space-y-2">
        <p className="text-sm font-medium">
          {draft.method === 'header' ? 'Headers' : 'Extra headers (optional)'}
        </p>
        <p className="text-xs text-muted-foreground">
          {draft.method === 'header'
            ? 'The header that carries your key, and any others the server needs. Values are stored encrypted and never shown again.'
            : 'Any other headers the server needs. Values are stored encrypted and never shown again.'}
        </p>
        <McpHeaderRows
          rows={draft.headers}
          disabled={disabled}
          onChange={(headers) => update({ headers })}
        />
      </div>
    </div>
  )
}
