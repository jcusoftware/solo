import { h, render } from 'preact';
import { BuilderApp, createBuilderStore } from './app.mjs';

const params = new URLSearchParams(window.location.search);
const wasmUrl = params.get('wasm') || '/wasm/sws_wasm.js';
const canvasOrigin = params.get('canvasOrigin') || window.location.origin;

const store = createBuilderStore({ wasmUrl, canvasOrigin });

window.__swsBuilder = {
  loadIrJson: (irJson, opts) => store.loadIrJson(irJson, opts),
  saveViaAdapter: (fallbackSave) => store.saveLocal({ savePicker: null, fallbackSave }),
  exportIr: () => store.exportIr(),
  compileProduction: () => store.compileStaticSite(),
  getState: () => ({
    persistence: store.persistence.value,
    stateSummary: store.stateSummary.value,
    loadError: store.loadError.value,
    data: store.data.value,
    tokens: store.tokens.value,
    contrast: store.contrast.value,
    outline: store.outline.value,
    seoState: store.seoState.value,
    formsState: store.formsState.value,
    viewportPreset: store.viewportPreset.value,
    compilerDiagnostics: store.compilerDiagnostics.value,
    pluginDiagnostics: store.pluginDiagnostics.value,
    packDescriptors: store.packDescriptors.value,
  }),
};

const root = document.getElementById('sws-builder-root');
if (root) {
  render(h(BuilderApp, { store }), root);
}
