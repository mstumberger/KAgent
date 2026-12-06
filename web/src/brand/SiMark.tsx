// The System Interface mark as a component (brand.md section 1). The children are the
// literal string from mark.ts, so React does not rewrite an attribute; the string is static
// and is never data. Only the wrapper (size, aria) differs from the file copy.
import { MARK_CHILDREN, MARK_VIEWBOX } from "./mark";
import "./brand.css";

interface Props {
  /** The edge in pixels; omit to let the place set it with CSS. */
  size?: number;
  className?: string;
  /** Hidden from assistive technology (the default: the wordmark names it). */
  decorative?: boolean;
}

export default function SiMark({ size, className, decorative = true }: Props) {
  const box = size ? { width: size, height: size } : {};
  return (
    <svg
      viewBox={MARK_VIEWBOX}
      className={className}
      {...box}
      {...(decorative ? { "aria-hidden": true } : { role: "img", "aria-label": "Mark 1" })}
      dangerouslySetInnerHTML={{ __html: MARK_CHILDREN }}
    />
  );
}
