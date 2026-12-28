/** Where a CNC row is what the trader owns: shares, and a coin. */
const OWNED_ON = ['NSE', 'BSE', 'CRYPTO']

/**
 * The one word for the product of a position, whatever its broker calls it. A
 * derivative that is carried is NRML; a broker may have one word for all that is
 * carried (Nubra takes NRML and shows CNC). MIS is never the carried one. The
 * server's rule is `position_product` in brokers/common/mapping.rs.
 */
export function positionProduct(exchange: string, product: string | null | undefined): string {
  const told = (product ?? '').trim().toUpperCase()
  return told === 'CNC' && !OWNED_ON.includes(exchange) ? 'NRML' : told
}
