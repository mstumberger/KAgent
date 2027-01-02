// The library's built-in texts (flow-canvas.md section 9), said as this app says them.
export const ARIA = {
  "node.a11yDescription.default": "Press Enter or Space to select a box. Then the arrow keys move it, Delete removes it and w draws a wire from it. Escape clears.",
  "node.a11yDescription.keyboardDisabled": "Press Enter or Space to select a box. Escape clears.",
  "node.a11yDescription.ariaLiveMessage": ({ direction, x, y }: { direction: string; x: number; y: number }) => `Moved the box ${direction}, to x ${Math.round(x)}, y ${Math.round(y)}.`,
  "edge.a11yDescription.default": "Press Enter or Space to select a wire. Then Delete removes it. Escape clears.",
  "controls.ariaLabel": "Zoom and fit",
  "controls.zoomIn.ariaLabel": "Zoom in",
  "controls.zoomOut.ariaLabel": "Zoom out",
  "controls.fitView.ariaLabel": "Fit to the window",
  "minimap.ariaLabel": "Overview of the canvas",
  "handle.ariaLabel": "End of a wire",
};
