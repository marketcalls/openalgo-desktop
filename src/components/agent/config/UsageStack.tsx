/**
 * One chart of the Usage page: a week of days, stacked by series. Desktop only:
 * the web draws it with a dashboard library the desktop does not ship. The
 * table beside it carries the same figures for whoever cannot use the drawing.
 */

import type * as PlotlyTypes from 'plotly.js'
import { useMemo } from 'react'
import { type UsageChart, usageTraces } from '@/lib/agent/usageCharts'
import Plot from '@/lib/Plot2D'
import { PLOT_SANS, plotAxis, plotFrame, plotLook } from '@/lib/plotLook'
import { isLightTheme } from '@/lib/trading/chartTheme'
import { useThemeStore } from '@/stores/themeStore'

const HEIGHT = 260

export function UsageStack({ usage }: { usage: UsageChart }) {
  const { mode, appMode } = useThemeStore()
  const { data, layout } = useMemo(() => {
    const look = plotLook(mode, appMode)
    const axes: Partial<PlotlyTypes.Layout> = {
      xaxis: { ...plotAxis(look), type: 'category', fixedrange: true, showgrid: false },
      yaxis: { ...plotAxis(look), rangemode: 'tozero', fixedrange: true, tickformat: '~s' },
    }
    return {
      data: usageTraces(usage, isLightTheme(mode, appMode)),
      layout: {
        ...plotFrame(look),
        ...axes,
        barmode: 'stack',
        hovermode: 'x unified',
        height: HEIGHT,
        margin: { l: 8, r: 8, t: 8, b: 8 },
        showlegend: true,
        legend: { orientation: 'h', y: -0.2, font: { family: PLOT_SANS, size: 12 } },
      } satisfies Partial<PlotlyTypes.Layout>,
    }
  }, [usage, mode, appMode])
  return (
    <Plot
      data={data}
      layout={layout}
      config={{ displayModeBar: false, responsive: true }}
      useResizeHandler
      style={{ width: '100%', height: HEIGHT }}
    />
  )
}
