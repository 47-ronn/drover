import { Button } from "@drover/ui";

const DESIGN_MD_BASE = "https://github.com/47-ronn/drover";

export function DesignSystemShowcaseLink() {
  return (
    <Button
      nativeButton={false}
      size="sm"
      variant="outline"
      render={
        <a
          aria-label="Open DESIGN.md"
          data-testid="showcase-open-design-md"
          href={DESIGN_MD_BASE}
          target="_blank"
          rel="noreferrer"
        />
      }
    >
      Open DESIGN.md
    </Button>
  );
}
