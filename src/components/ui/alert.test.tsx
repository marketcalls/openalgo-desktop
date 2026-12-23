import { describe, expect, it } from 'vitest'
import { axe } from '@/test/a11y-utils'
import { render, screen } from '@/test/test-utils'
import { Alert, AlertDescription, AlertTitle } from './alert'

describe('Alert', () => {
  it('adds no heading, so it breaks no page outline', async () => {
    const { container } = render(
      <main>
        <h1>TradingView</h1>
        <Alert>
          <AlertTitle>Webhook URL not accessible!</AlertTitle>
          <AlertDescription>TradingView cannot reach this computer.</AlertDescription>
        </Alert>
        <h2>Configuration</h2>
      </main>
    )

    expect(screen.getByRole('alert')).toHaveTextContent('Webhook URL not accessible!')
    expect(screen.getAllByRole('heading').map((h) => h.textContent)).toEqual([
      'TradingView',
      'Configuration',
    ])
    const results = await axe(container, { runOnly: { type: 'rule', values: ['heading-order'] } })
    expect(results).toHaveNoViolations()
  })
})
