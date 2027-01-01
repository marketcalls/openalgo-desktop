import type { Plugin } from 'vite'

/** Text a package's module holds once, and what stands in its place. */
type Change = readonly [was: string, is: string]

interface Patch {
  module: RegExp
  changes: readonly Change[]
}

const LANGUAGE = /[\\/]@openuidev[\\/]lang-core[\\/]dist[\\/]validation-[\w-]+\.mjs$/
const PARTS = String.raw`[\\/]@openuidev[\\/]intelligent-ui-library[\\/]dist[\\/]lib[\\/]`
const FUNCTIONS = String.raw`${PARTS}functions[\\/]`
const BOARD_LIBRARY = String.raw`[\\/]@openuidev[\\/]dashboard-library[\\/]dist[\\/]`
const BOARD = String.raw`${BOARD_LIBRARY}components[\\/]`
const STATES_IMPORT = 'import { Empty } from "../../shared/States/States.mjs";'
const STEPS_NOTE_IMPORT = 'import { stepsNote } from "../../shared/PartNote/PartNote.mjs";'
/** Steps that add up to each other are drawn when every one of them is known. */
const STEPS_NOTE = `function stepsNote(names) {
	return /* @__PURE__ */ jsx(PartNote, { children: \`Not drawn: each step adds to the one before it, and \${names.length === 1 ? "one has" : \`\${names.length} have\`} no value: \${names.join(", ")}\` });
}
`

/** How a card of OpenAlgo writes a figure it does not have (`snapshot/parts.tsx`). */
const MARK = '--'

/** A value no figure can be worked out from, and a sum of two that are known. */
const MISSING = `const isMissing = (val) => {
	if (typeof val === "number") return Number.isNaN(val);
	if (typeof val === "string") return val.trim() === "" || Number.isNaN(Number(val));
	return typeof val !== "boolean";
};
const known = (left, right, fn) => isMissing(left) || isMissing(right) ? null : fn(toNumber(left), toNumber(right));
const isKnownList = (numbers) => Array.isArray(numbers) && !numbers.some(isMissing);
`

/**
 * What one pass over a view may make. Each node made costs ten, each item of a
 * list and each letter of a text one; what is drawn is counted once more, as
 * the library shares a part that is named twice until it is drawn.
 */
const LIMITS = `const MOST_WORK = 1e7;
const MOST_MILLISECONDS = 5e3;
const LONGEST_TEXT = 2e4;
const MOST_DRAWN = 5e5;
const MOST_LETTERS = 4e6;
const CHARTS = new Set(["Bars", "Candlestick", "Chart", "Cohorts", "Distribution", "Donut", "Dumbbell", "Flow", "Funnel", "Heatmap", "Intervals", "LiveCombo", "LiveDepth", "LiveQuote", "LiveTable", "Payoff", "Scatter", "SmallMultiples", "Sparkline", "Split", "TimeSeries", "Treemap", "Trend", "Waterfall"]);
const TOO_LARGE = "the view stands for more than one view may draw";
let pass = null;
function spend(cost) {
	if (!pass) return;
	pass.left -= cost;
	pass.calls += 1;
	if (pass.calls % 1024 === 0 && performance.now() > pass.until) pass.left = -1;
	if (pass.left < 0) throw new Error(TOO_LARGE);
}
function newPass(run) {
	const around = pass;
	pass = { left: MOST_WORK, calls: 0, until: performance.now() + MOST_MILLISECONDS };
	try {
		return run();
	} finally {
		pass = around;
	}
}
function short(text) {
	if (text.length > LONGEST_TEXT) throw new Error("a text in the view is longer than one may be");
	return text;
}
function plainText(value) {
	if (!Array.isArray(value)) return String(value);
	return value.reduce((text, item, at) => short(text + (at ? "," : "") + (item == null ? "" : plainText(item))), "");
}
function isDrawable(root) {
	let left = MOST_DRAWN;
	let letters = MOST_LETTERS;
	const pending = [root];
	while (pending.length > 0) {
		const value = pending.pop();
		left -= 1;
		if (typeof value === "string") letters -= value.length;
		else if (Array.isArray(value)) {
			if (value.length > left) return false;
			for (const item of value) pending.push(item);
		} else if (isElementNode(value)) {
			left -= CHARTS.has(value.typeName) ? 2500 : 25;
			pending.push(value.props);
		} else if (value && typeof value === "object" && !isASTNode(value)) for (const key in value) pending.push(value[key]);
		if (left < 0 || letters < 0) return false;
	}
	return true;
}
function evaluate(node, context, schemaCtx) {
	if (!pass) return newPass(() => evaluate(node, context, schemaCtx));
	spend(10);
	const value = evaluateNode(node, context, schemaCtx);
	if (typeof value === "string" || Array.isArray(value)) spend(value.length);
	return value;
}
`

const compared = (op: string): Change => [
  `case "${op}": return toNumber(left) ${op} toNumber(right);`,
  `case "${op}": return known(left, right, (a, b) => a ${op} b) === true;`,
]
const filtered = (op: string): Change => [
  `case "${op}": return toNumber(v) ${op} toNumber(value);`,
  `case "${op}": return known(v, value, (a, b) => a ${op} b) === true;`,
]
const divided = (op: string): Change => [
  `case "${op}": return toNumber(right) === 0 ? 0 : toNumber(left) ${op} toNumber(right);`,
  `case "${op}": return known(left, right, (a, b) => b === 0 ? null : a ${op} b);`,
]
const ranked = (how: 'min' | 'max'): Change => [
  `numbers.length ? numbers.reduce((acc, b) => Math.${how}(acc, toNumber(b)), toNumber(numbers[0])) : 0`,
  `numbers.length && isKnownList(numbers) ? numbers.reduce((acc, b) => Math.${how}(acc, toNumber(b)), toNumber(numbers[0])) : null`,
]

const PATCHES: readonly Patch[] = [
  {
    module: LANGUAGE,
    changes: [
      ['const sumOf = ', `${MISSING}const sumOf = `],
      [': fn(toNumber(value));', ': isMissing(value) ? null : fn(toNumber(value));'],
      [
        'Array.isArray(numbers) ? sumOf(numbers) : 0',
        'isKnownList(numbers) ? sumOf(numbers) : null',
      ],
      [
        'numbers.length ? sumOf(numbers) / numbers.length : 0',
        'numbers.length && isKnownList(numbers) ? sumOf(numbers) / numbers.length : null',
      ],
      ranked('min'),
      ranked('max'),
      ...['>', '<', '>=', '<='].flatMap((op) => [compared(op), filtered(op)]),
      divided('/'),
      divided('%'),
      [
        'return toNumber(left) + toNumber(right);',
        'return known(left, right, (a, b) => a + b);',
      ],
      [
        'case "-": return toNumber(left) - toNumber(right);',
        'case "-": return known(left, right, (a, b) => a - b);',
      ],
      [
        'case "*": return toNumber(left) * toNumber(right);',
        'case "*": return known(left, right, (a, b) => a * b);',
      ],
      [
        'return -toNumber(evaluate(node.operand, context));',
        'return known(0, evaluate(node.operand, context), (a, b) => a - b);',
      ],
      [
        'return String(left ?? "") + String(right ?? "");',
        `return short(plainText(left ?? "${MARK}") + plainText(right ?? "${MARK}"));`,
      ],
      ['return obj[toNumber(idx)];', 'return isMissing(idx) ? null : obj[toNumber(idx)];'],
      [
        'function evaluate(node, context, schemaCtx) {',
        `${LIMITS}function evaluateNode(node, context, schemaCtx) {`,
      ],
      ['function toLiteralAST(value) {', 'function toLiteralAST(value) {\n\tspend(2);'],
      [
        'function substituteRef(node, varName, value) {',
        'function substituteRef(node, varName, value) {\n\tspend(2);',
      ],
      [
        'function extractStatements(stmts, ctx, partialRef) {',
        'function extractStatements(stmts, ctx, partialRef) {\n\treturn newPass(() => statementsOf(stmts, ctx, partialRef));\n}\nfunction statementsOf(stmts, ctx, partialRef) {',
      ],
      [
        'function evaluateStatements(next, context, options) {',
        'function evaluateStatements(next, context, options) {\n\t\treturn newPass(() => readStatements(next, context, options));\n\t}\n\tfunction readStatements(next, context, options) {',
      ],
      [
        'function evaluateRoot(result, evalCtx) {',
        `function evaluateRoot(result, evalCtx) {
	return newPass(() => {
		const root = evaluateWholeRoot(result, evalCtx);
		if (pass.left >= 0 && isDrawable(root)) return root;
		evalCtx.errors?.push({ source: "runtime", code: "view-too-large", statementId: "root", message: TOO_LARGE });
		return null;
	});
}
function evaluateWholeRoot(result, evalCtx) {`,
      ],
      // A list that is missing has no length to show.
      [
        'fn: ({ array }) => Array.isArray(array) ? array.length : 0',
        'fn: ({ array }) => Array.isArray(array) ? array.length : array == null ? null : 0',
      ],
      // A prop that could not be worked out is missing, not its own program.
      ['evaluated[key] = value;\n\t\t\treport(', 'evaluated[key] = null;\n\t\t\treport('],
    ],
  },
  {
    module: /[\\/]@openuidev[\\/]react-lang[\\/]dist[\\/]index\.mjs$/,
    changes: [
      // A click whose value is past the limits leaves the pick as it was.
      [
        'const value = evaluate(step.valueAST, evaluationContext);\n\t\t\t\t\tstore.set(step.target, value);',
        'let value;\n\t\t\t\t\ttry {\n\t\t\t\t\t\tvalue = evaluate(step.valueAST, evaluationContext);\n\t\t\t\t\t} catch (error) {\n\t\t\t\t\t\tconsole.warn(`[openui] ${step.target} was not changed: ${error.message}`);\n\t\t\t\t\t\tbreak;\n\t\t\t\t\t}\n\t\t\t\t\tstore.set(step.target, value);',
      ],
    ],
  },
  {
    module: new RegExp(`${FUNCTIONS}helpers\\.mjs$`),
    changes: [
      [
        '.filter((v) => v !== null);\n\tif (!values.length) return 0;',
        ';\n\tif (!values.length) return how === "sum" ? 0 : null;\n\tif (values.includes(null)) return null;',
      ],
    ],
  },
  {
    module: new RegExp(`${FUNCTIONS}data\\.mjs$`),
    changes: [
      [
        'const cols = [...groups(rows, colKey).keys()].map(String);',
        'const cols = [...groups(rows, colKey).keys()].map(String);\n\t\tif (cols.length * rows.length > 3e5) throw new Error("the table would be too large");',
      ],
      [
        'rows.map((row) => total += toNum(read(row, field)) ?? 0)',
        'rows.map((row) => {\n\t\t\t\tconst v = toNum(read(row, field));\n\t\t\t\treturn total = total === null || v === null ? null : total + v;\n\t\t\t})',
      ],
      [
        'rows.map((row) => toNum(read(row, field)) ?? 0)',
        'rows.map((row) => toNum(read(row, field)))',
      ],
      [
        'return span.reduce((a, b) => a + b, 0) / span.length;',
        'return span.includes(null) ? null : span.reduce((a, b) => a + b, 0) / span.length;',
      ],
    ],
  },
  {
    module: new RegExp(`${FUNCTIONS}text\\.mjs$`),
    changes: [
      [
        'const textFunctions = [',
        `const LONGEST_TEXT = 2e4;
const short = (text) => {
	if (text.length > LONGEST_TEXT) throw new Error("the text would be too long");
	return text;
};
/** An object's text, given up once it is too long. */
const objectText = (value) => {
	let letters = 0;
	return JSON.stringify(value, (key, part) => {
		letters += key.length + (typeof part === "string" ? part.length : 1);
		if (letters > LONGEST_TEXT) throw new Error("the text would be too long");
		return part;
	});
};
const replaced = (text, find, replacement) => {
	const parts = text.split(find);
	const length = text.length + (parts.length - 1) * (replacement.length - find.length);
	if (length > Math.max(LONGEST_TEXT, text.length)) throw new Error("the text would be too long");
	return parts.join(replacement);
};
const textFunctions = [`,
      ],
      [
        '.map((v) => typeof v === "object" ? JSON.stringify(v) : String(v)).join(sep)',
        '.reduce((text, v) => short((text === null ? "" : text + sep) + (typeof v === "object" ? objectText(v) : String(v))), null) ?? ""',
      ],
      ['text.split(find).join(replacement)', 'replaced(text, find, replacement)'],
    ],
  },
  {
    module: new RegExp(`${PARTS}(Title|Caption|Badge)[\\\\/]index\\.mjs$`),
    changes: [['str(props.text)', `str(props.text ?? "${MARK}")`]],
  },
  {
    module: new RegExp(`${PARTS}Text[\\\\/]index\\.mjs$`),
    changes: [
      ['str(part)', `str(part ?? "${MARK}")`],
      ['str(props.text)', `str(props.text ?? "${MARK}")`],
    ],
  },
  {
    module: new RegExp(`${PARTS}Table[\\\\/]index\\.mjs$`),
    changes: [['inline(String(value ?? ""', `inline(String(value ?? "${MARK}"`]],
  },
  {
    // A list without a label or a prompt would have no name to be called by.
    module: new RegExp(`${PARTS}Select[\\\\/]index\\.mjs$`),
    changes: [
      [
        '"aria-label": props.label ? void 0 : props.placeholder,',
        '"aria-label": props.label ? void 0 : props.placeholder ?? "Choose",',
      ],
    ],
  },
  {
    // zod tries once, as it loads, whether it may write code of its own. The
    // app's policy says no, and would report the attempt on every page with a view.
    module: /[\\/]zod[\\/]v4[\\/]core[\\/]core\.js$/,
    changes: [
      [
        '(_a.__zod_globalConfig = {});',
        '(_a.__zod_globalConfig = { jitless: true });',
      ],
    ],
  },
  {
    module: new RegExp(`${BOARD}tables[\\\\/]Table[\\\\/]Table\\.mjs$`),
    changes: [
      [
        'const numbers = order.map((row) => column.values[row]).filter((v) => typeof v === "number");',
        'const gap = column.total && order.some((row) => column.values[row] == null);\n\t\t\t\t\t\t\tconst numbers = order.map((row) => column.values[row]).filter((v) => typeof v === "number");',
      ],
      [
        'children: c === totalLabelAt ? "Total" : value !== null ? fmt(column)(value) : ""',
        'children: c === totalLabelAt ? "Total" : gap ? "\u2014" : value !== null ? fmt(column)(value) : ""',
      ],
    ],
  },
  {
    module: new RegExp(`${BOARD}shared[\\\\/]PartNote[\\\\/]PartNote\\.mjs$`),
    changes: [
      [
        'function partsNote(names) {',
        `${STEPS_NOTE}function partsNote(all, labels, values) {
	const missing = labels.filter((_, i) => values[i] == null || values[i] === "" || !Number.isFinite(Number(values[i])));
	const names = all.filter((name) => !missing.includes(name));
	const unknown = missing.length ? \`\${missing.length === 1 ? "1 part has" : \`\${missing.length} parts have\`} no value, so the shares and the total leave \${missing.length === 1 ? "it" : "them"} out: \${missing.join(", ")}\` : "";
	if (unknown && !names.length) return /* @__PURE__ */ jsx(PartNote, { children: unknown });
	if (unknown) return /* @__PURE__ */ jsx(PartNote, { children: \`\${unknown}. Not drawn, zero or below: \${names.join(", ")}\` });`,
      ],
      ['export { PartNote, ', 'export { PartNote, stepsNote, '],
    ],
  },
  {
    module: new RegExp(`${BOARD}metrics[\\\\/]Kpi[\\\\/]Kpi\\.mjs$`),
    changes: [
      [
        'partsNote(dropped)',
        'partsNote(dropped, parts.map((part) => part.label), parts.map((part) => part.value))',
      ],
      [
        'props.split.filter((part) => part && typeof part.value === "number")',
        'props.split.filter(Boolean)',
      ],
    ],
  },
  {
    module:
      /[\\/]@openuidev[\\/]dashboard-library[\\/]dist[\\/]lib[\\/]metrics[\\/]Kpi[\\/]index\.mjs$/,
    changes: [['value: values[i] ?? 0', 'value: values[i] ?? null']],
  },
  ...['Donut', 'SegmentedBar', 'Treemap'].map((name) => ({
    module: new RegExp(`${BOARD}composition[\\\\/]${name}[\\\\/]${name}\\.mjs$`),
    changes: [['partsNote(dropped)', 'partsNote(dropped, labels, props.values ?? [])']] as [
      string,
      string,
    ][],
  })),
  {
    module: new RegExp(`${BOARD}composition[\\\\/]Waterfall[\\\\/]Waterfall\\.mjs$`),
    changes: [
      [STATES_IMPORT, `${STATES_IMPORT}\n${STEPS_NOTE_IMPORT}`],
      [
        'if (!labels.length) return /* @__PURE__ */ jsx(Empty, {});',
        'if (!labels.length) return /* @__PURE__ */ jsx(Empty, {});\n\tconst unknown = labels.filter((label, i) => toNumbers(props.values)[i] == null && !(i > 0 && subtotals.has(label)));\n\tif (unknown.length) return stepsNote(unknown);',
      ],
    ],
  },
  {
    module: new RegExp(`${BOARD}flow[\\\\/]Flow[\\\\/]Flow\\.mjs$`),
    changes: [
      [
        '"1 link not drawn, zero or below or unnamed: "',
        '"1 link not drawn, without a value, zero or below, or unnamed: "',
      ],
      [
        'links not drawn, zero or below or unnamed: `',
        'links not drawn, without a value, zero or below, or unnamed: `',
      ],
    ],
  },
  ...['GeoMap', 'PointMap'].map((name) => ({
    module: new RegExp(`${BOARD_LIBRARY}lib[\\\\/]maps[\\\\/]${name}[\\\\/]index\\.mjs$`),
    changes: [
      [
        `import { ${name} } from "../../../components/maps/${name}/${name}.mjs";`,
        `const ${name} = () => null;`,
      ] as const,
    ],
  })),
  {
    module: new RegExp(`${BOARD}flow[\\\\/]Funnel[\\\\/]Funnel\\.mjs$`),
    changes: [
      [STATES_IMPORT, `${STATES_IMPORT}\n${STEPS_NOTE_IMPORT}`],
      [
        'if (!steps.length || !top) return /* @__PURE__ */ jsx(Empty, {});',
        'const unknown = steps.filter((_, i) => [props.values, ...props.segments.map((segment) => segment.values)].some((each) => toNumbers(each)[i] == null));\n\tif (unknown.length) return stepsNote(unknown);\n\tif (!steps.length || !top) return /* @__PURE__ */ jsx(Empty, {});',
      ],
    ],
  },
]

/**
 * Desktop only: changes to the language a view runs in.
 *
 * **A missing figure stays missing.** @openuidev/lang-core 1.3.0 takes a value
 * that is no number for 0 in every sum, average, comparison and calculation a
 * view makes, so the total of a column with a gap, or of a read that failed,
 * would stand there as if it were known. OpenAlgo web does not see it, because
 * its option chain writes a missing open interest as 0; the desktop keeps it
 * missing (CLAUDE.md). A figure worked out from one that is missing is missing
 * here, as is one divided by zero, and a comparison with one is false. Where a
 * missing figure is shown, the view writes `--`, as OpenAlgo's own cards do.
 *
 * **What one view may make is bounded.** A few lines can stand for gigabytes:
 * a loop inside a loop, a text joined to itself by each `$variable`, a list
 * drawn under its name a thousand times. `render_ui` refuses what it can see of
 * that (`src-tauri/src/agent/openui/budget.rs`), and only the page knows what
 * was read and picked. A pass that goes past its work, or past five seconds,
 * draws nothing and says so, and no text it joins grows past the longest
 * program.
 *
 * **No map.** The library draws a country's borders from world-atlas, which
 * leaves parts of India out of India (`MAP_COMPONENTS` in `dashboardViews.ts`).
 * Its map parts, and with them the files of borders, are not in the build.
 *
 * With them go a name for a list without one, and zod told not to try `new
 * Function`, which the app's policy refuses.
 *
 * A module whose code no longer reads as expected fails the build instead.
 *
 * @param code - The module's source.
 * @param id - The module's resolved path, query removed.
 * @returns The source to use, or `null` for any other module.
 */
export function changedViewLanguage(code: string, id: string): string | null {
  const patches = PATCHES.filter((each) => each.module.test(id))
  if (patches.length === 0) return null
  return patches
    .flatMap((patch) => patch.changes)
    .reduce((text, [was, is]) => {
      const found = text.split(was).length - 1
      if (found !== 1) {
        throw new Error(
          `${id} holds ${found} of "${was}", not 1: check how a view counts a missing figure, what bounds it, and that no map is in it, before upgrading @openuidev`
        )
      }
      return text.replace(was, () => is)
    }, code)
}

/** The packages that bring a country's borders. */
const BORDERS = /^(?:world-atlas|us-atlas|topojson-client)(?:[\\/]|$)/

/** Whether a file is of borders, in the format these packages use (TopoJSON). */
const holdsBorders = (text: string) => /\bTopology\b/.test(text) && /\barcs\b/.test(text)

/**
 * Vite, Vitest and dependency pre-bundling plugin applying
 * {@link changedViewLanguage}. A build that would hold a country's borders
 * fails, whichever module brings them.
 */
export function viewLanguage(): Plugin {
  return {
    name: 'view-language',
    enforce: 'pre',
    resolveId(source, importer) {
      if (BORDERS.test(source)) {
        throw new Error(`${importer} brings a map (${source}), and OpenAlgo Desktop ships none`)
      }
    },
    generateBundle(_, bundle) {
      for (const [name, file] of Object.entries(bundle)) {
        const text = file.type === 'chunk' ? file.code : String(file.source)
        if (holdsBorders(text)) {
          throw new Error(`${name} holds a map's borders, and OpenAlgo Desktop ships none`)
        }
      }
    },
    transform(code, id) {
      const changed = changedViewLanguage(code, id.split('?')[0])
      return changed === null ? null : { code: changed, map: null }
    },
  }
}
