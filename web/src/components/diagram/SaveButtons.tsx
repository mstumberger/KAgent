// The two save buttons of a diagram's header (diagrams.md section 9.6). `root` holds the drawing they save.
import { useState, type RefObject } from "react";
import { savePng, saveSvg } from "./export";

export default function SaveButtons({ root, title }: { root: RefObject<HTMLElement | null>; title: string }) {
  const [failed, setFailed] = useState(false);
  const save = async (as: (el: Element, title: string) => unknown) => {
    setFailed(false);
    try {
      if (root.current) await as(root.current, title);
    } catch (error) {
      console.error(error);
      setFailed(true);
    }
  };
  return (
    <>
      <button type="button" className="dg-button" onClick={() => void save(saveSvg)}>Save as SVG</button>
      <button type="button" className="dg-button" onClick={() => void save(savePng)}>Save as PNG</button>
      {failed ? <span className="dg-failed" role="alert">could not be saved</span> : null}
    </>
  );
}
