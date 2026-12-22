import "@web/components/Suspense/loading.css";

const DOTS = [42, 60, 78];

/** An answer is being typed. */
export function DefaultLoading({ label = "Opening Copilot" }: { label?: string }) {
  return (
    <div role="status" className="app-loading">
      <svg aria-hidden="true" className="app-loading-art" viewBox="0 0 120 80">
        <path
          className="art-panel"
          d="M28 10H92a14 14 0 0 1 14 14v22a14 14 0 0 1-14 14H46L30 72V60h-2a14 14 0 0 1-14-14V24a14 14 0 0 1 14-14Z"
        />
        {DOTS.map((x, index) => (
          <circle
            key={x}
            className="art-accent art-type"
            cx={x}
            cy={37}
            r={5}
            style={{ animationDelay: `${index * 0.16}s` }}
          />
        ))}
      </svg>
      {label}
    </div>
  );
}
