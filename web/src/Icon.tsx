// Render a vendored WordCraft SVG icon by name. The SVG uses `currentColor`, so
// it inherits the button's text colour (and the forkable theme). We inject the
// raw markup; the source is our own vendored asset set, not user content.

import { iconSvg } from "./icons";

export function Icon({ name, className }: { name: string; className?: string }) {
  const svg = iconSvg(name);
  if (!svg) return null;
  return (
    <span
      className={`icon${className ? ` ${className}` : ""}`}
      aria-hidden
      // eslint-disable-next-line react/no-danger
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  );
}
