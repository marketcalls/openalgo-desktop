import { describe, expect, it } from 'vitest'
import { newHeader } from './mcpHeaders'
import { movedKeyProblem, sameServer } from './mcpServerMove'

const FROM = 'https://mcp.acme.example/mcp'

describe('sameServer', () => {
  // The same cases as `one_server_is_one_scheme_host_and_port` in Rust.
  it.each([
    ['https://mcp.acme.example/v2/mcp?region=eu', true],
    ['https://MCP.acme.example:443/mcp', true],
    ['https://mcp.acme.example:8443/mcp', false],
    ['http://mcp.acme.example/mcp', false],
    ['https://acme.example/mcp', false],
    ['https://mcp.acme.example.evil.example/mcp', false],
    ['not an address', false],
  ])('%s is the same server: %s', (other, same) => {
    expect(sameServer(FROM, other)).toBe(same)
  })
})

describe('movedKeyProblem', () => {
  const kept = newHeader({ name: 'X-Api-Key', saved: true })

  it('asks again for each value kept from another server', () => {
    const rows = [kept, newHeader({ name: 'X-Team', saved: true })]
    expect(movedKeyProblem(rows, FROM, 'https://other.example/mcp')).toContain(
      'Enter the value of X-Api-Key and X-Team again'
    )
  })

  it('has nothing to ask when the server is the same, or every value is new', () => {
    const typed = newHeader({ name: 'X-Api-Key', saved: true, value: 'typed-value' })
    expect(movedKeyProblem([kept], FROM, `${FROM}/v2`)).toBeNull()
    expect(movedKeyProblem([typed], FROM, 'https://other.example/mcp')).toBeNull()
    expect(movedKeyProblem([], FROM, 'https://other.example/mcp')).toBeNull()
  })
})
