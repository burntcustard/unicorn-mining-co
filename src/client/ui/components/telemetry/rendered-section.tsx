import { formatMetric } from './metric';

export type FrameMetrics = {
  frameTime: number;
  renderTime: number;
  scaleX: number;
  offsetX: number;
  offsetY: number;
};

export const RenderedSection = ({
  frame,
  rows,
}: {
  frame?: FrameMetrics;
  rows: string;
}) => (
  <div class="telemetry-rendered grid gap-2" hidden={!frame}>
    <strong>Rendered</strong>
    <div class="telemetry-frame">
      {frame && (
        <>
          <div>Frame time {frame.frameTime} ms</div>
          <div>Render time (CPU) {frame.renderTime} ms</div>
          <div>Scale {frame.scaleX.toFixed(6)} px/m</div>
          <div>
            Offset pos {formatMetric(frame.offsetX)}/
            {formatMetric(frame.offsetY)} px
          </div>
        </>
      )}
    </div>
    {rows}
  </div>
);
