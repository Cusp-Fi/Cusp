import { motion, useReducedMotion } from "framer-motion";

interface HealthGaugeProps {
  healthFactor: number;
  size?: number;
}

const HealthGauge = ({ healthFactor, size = 80 }: HealthGaugeProps) => {
  const shouldReduceMotion = useReducedMotion();
  const minHealthFactor = 1;
  const greenHealthFactor = 2;
  const fullGaugeHealthFactor = 5;

  const getColor = (hf: number) => {
    if (hf >= greenHealthFactor) return "hsl(var(--cusp-green))";
    if (hf <= 1.25) return "hsl(var(--cusp-red))";
    return "hsl(var(--cusp-amber))";
  };

  const color = getColor(healthFactor);
  const normalized = Math.max(
    0,
    Math.min((healthFactor - minHealthFactor) / (fullGaugeHealthFactor - minHealthFactor), 1),
  );
  const strokeWidth = 6;
  const radius = (size - strokeWidth) / 2;
  const circumference = Math.PI * radius;
  const offset = circumference * (1 - normalized);
  const isLow = healthFactor <= 1.25;
  const isStrong = healthFactor > 5;
  const displayValue = healthFactor.toFixed(2);
  const strongIconSize = Math.max(12, Math.round(size * 0.2));

  return (
    <div className="flex flex-col items-center gap-1">
      <div
        className={`relative ${isLow ? "animate-pulse-red" : ""}`}
        style={{ width: size, height: size / 2 + 10 }}
        role="img"
        aria-label={`Health factor ${displayValue}`}
        title={`Health factor ${displayValue}`}
      >
        <svg width={size} height={size / 2 + 10} viewBox={`0 0 ${size} ${size / 2 + 10}`}>
          <path
            d={`M ${strokeWidth / 2} ${size / 2} A ${radius} ${radius} 0 0 1 ${size - strokeWidth / 2} ${size / 2}`}
            fill="none"
            stroke="hsl(var(--muted))"
            strokeWidth={strokeWidth}
            strokeLinecap="round"
          />
          <motion.path
            d={`M ${strokeWidth / 2} ${size / 2} A ${radius} ${radius} 0 0 1 ${size - strokeWidth / 2} ${size / 2}`}
            fill="none"
            stroke={color}
            strokeWidth={strokeWidth}
            strokeLinecap="round"
            strokeDasharray={circumference}
            initial={shouldReduceMotion ? false : { strokeDashoffset: circumference }}
            animate={{ strokeDashoffset: offset }}
            transition={shouldReduceMotion ? { duration: 0 } : { duration: 1, ease: "easeOut" }}
          />
        </svg>
        {isStrong ? (
          <motion.span
            aria-hidden="true"
            className="absolute right-0 top-1 leading-none"
            style={{ fontSize: strongIconSize }}
            initial={shouldReduceMotion ? false : { scale: 0.8, opacity: 0, y: 2 }}
            animate={shouldReduceMotion ? { scale: 1, opacity: 1, y: 0 } : { scale: [0.9, 1.16, 1], opacity: 1, y: 0 }}
            transition={shouldReduceMotion ? { duration: 0 } : { duration: 0.45, ease: "easeOut" }}
          >
            💪
          </motion.span>
        ) : null}
        <div className="absolute inset-0 flex items-end justify-center pb-0">
          <span className="font-mono text-sm font-semibold" style={{ color }}>
            {displayValue}
          </span>
        </div>
      </div>
      <span className="text-[10px] text-muted-foreground uppercase tracking-wider">Health</span>
    </div>
  );
};

export default HealthGauge;
