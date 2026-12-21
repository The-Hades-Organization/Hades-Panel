// Gera `crates/hades-panel-app/src/tours/tours.json` a partir dos tours por página do painel web
// (`kit/panel/ui/pages/<id>.tour.tsx` da skill). Rode de novo quando um tour mudar lá:
//
//   bun scripts/gerar-tours.ts <raiz da skill> > crates/hades-panel-app/src/tours/tours.json
//
// Cada arquivo roda como no navegador, com um `HadesCore.registerTour` que só anota. A prévia (`preview`) roda com o
// relógio parado em T0; datas ISO perto de T0 viram `@agora<+-ms>`, e o app as remonta na hora do tour (números em
// segundos ou ms perto de T0 são deslocados pelo app). Ficam de fora as páginas que são apps de ferramenta.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const FORA = new Set(["argos", "canvas", "caronte", "cerberus", "thanatos"]);
const T0 = 2_000_000_000_000;
const JANELA = 400 * 24 * 3600 * 1000;

const raiz = process.argv[2];
if (!raiz) throw new Error("uso: bun scripts/gerar-tours.ts <raiz da skill>");
const pasta = join(raiz, "kit/panel/ui/pages");
const transpiler = new Bun.Transpiler({ loader: "tsx" });
Date.now = () => T0;

const marcar = (v: unknown): unknown => {
  if (Array.isArray(v)) return v.map(marcar);
  if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, marcar(x)]));
  if (typeof v === "string" && /^\d{4}-\d\d-\d\dT/.test(v)) {
    const ms = Date.parse(v);
    if (Number.isFinite(ms) && Math.abs(ms - T0) < JANELA) return `@agora${ms - T0 >= 0 ? "+" : ""}${ms - T0}`;
  }
  return v;
};

const tours: unknown[] = [];
for (const nome of readdirSync(pasta).sort()) {
  const m = /^([\w-]+)\.tour\.tsx$/.exec(nome);
  if (!m || FORA.has(m[1])) continue;
  const registrados: [string, { steps: unknown[]; preview?: () => unknown }][] = [];
  const core = { registerTour: (id: string, def: { steps: unknown[]; preview?: () => unknown }) => registrados.push([id, def]) };
  new Function("HadesCore", transpiler.transformSync(readFileSync(join(pasta, nome), "utf8")))(core);
  for (const [pagina, def] of registrados) {
    tours.push({ pagina, passos: def.steps, previa: def.preview ? marcar(def.preview()) : null });
  }
}
console.log(JSON.stringify({ t0: T0, tours }, null, 1));
