import type { PreviewDelta, PreviewPageSnapshot } from '@solo-website-system/studio-engine';

export interface SelectionRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface CanvasGeometryEvent {
  uid: string | null;
  found: boolean;
  rect: SelectionRect | null;
  scroll: { x: number; y: number };
  viewport: { width: number; height: number };
}

export interface CanvasApplyAck {
  seq: number;
  kind: string;
}

export declare const CANVAS_HTML: string;
export declare const CANVAS_IFRAME_SANDBOX: 'allow-scripts';
export declare const CANVAS_REFERRER_POLICY: 'no-referrer';

export declare function generateNonce(): string;

export declare class CanvasHost {
  readonly isConnected: boolean;
  readonly nonce: string | null;

  mount(iframe: HTMLIFrameElement, canvasOrigin: string, timeoutMs?: number): Promise<void>;
  mountPage(snapshot: PreviewPageSnapshot): Promise<CanvasApplyAck>;
  applyDelta(delta: PreviewDelta): Promise<CanvasApplyAck>;
  applyTokenCss(tokenCss: string): Promise<CanvasApplyAck>;
  setSelection(uid: string | null): Promise<CanvasGeometryEvent>;
  requestGeometry(uid?: string | null): Promise<CanvasGeometryEvent>;
  onSelect(callback: (event: CanvasGeometryEvent) => void): () => void;
  onGeometry(callback: (event: CanvasGeometryEvent) => void): () => void;
  destroy(): void;
}
