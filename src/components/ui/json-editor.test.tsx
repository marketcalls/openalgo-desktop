import { describe, expect, it } from 'vitest'
import { axe } from '@/test/a11y-utils'
import { render, screen } from '@/test/test-utils'
import { JsonEditor } from './json-editor'

describe('JsonEditor', () => {
  it('tells a screen reader what it holds', async () => {
    const { container } = render(<JsonEditor label="Request body (JSON)" value='{"a": 1}' />)

    expect(await screen.findByRole('textbox', { name: 'Request body (JSON)' })).toBeInTheDocument()
    const results = await axe(container, {
      runOnly: { type: 'rule', values: ['aria-input-field-name'] },
    })
    expect(results).toHaveNoViolations()
  })

  it('keeps the name of one it only shows', async () => {
    render(<JsonEditor label="Response Data" value="{}" readOnly lineWrapping={false} />)

    expect(await screen.findByRole('textbox', { name: 'Response Data' })).toHaveAttribute(
      'aria-readonly',
      'true'
    )
  })
})
