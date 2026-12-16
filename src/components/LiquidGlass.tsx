import React from 'react'

interface LiquidGlassProps extends React.HTMLAttributes<HTMLDivElement> {
  children: React.ReactNode
  radius?: number
  bezelWidth?: number
  refractionScale?: number
  refract?: boolean
  interactive?: boolean
}

/**
 * Optical Apple Liquid Glass container:
 * - GPU-composited backdrop blur & saturation without expensive SVG feDisplacementMap readbacks
 * - Multi-layer directional specular rim + inner bevel highlight + pointer sheen via `.liquid-glass`
 */
export function LiquidGlass({
  children,
  className = '',
  radius = 22,
  bezelWidth: _bezelWidth = 16,
  refractionScale: _refractionScale = 18,
  refract = true,
  interactive = true,
  style,
  onMouseMove,
  ...rest
}: LiquidGlassProps) {
  return (
    <div
      onMouseMove={onMouseMove}
      style={{
        borderRadius: `${radius}px`,
        ...(refract
          ? {
              backdropFilter: 'blur(12px) saturate(145%) brightness(1.03)',
              WebkitBackdropFilter: 'blur(12px) saturate(145%) brightness(1.03)',
            }
          : {}),
        ...style,
      }}
      className={`liquid-glass ${interactive ? 'glass-interactive group/glass' : ''} overflow-hidden ${className}`}
      {...rest}
    >
      {interactive && (
        <div className="pointer-events-none absolute inset-0 opacity-0 group-hover/glass:opacity-100 transition-opacity duration-500 glass-interactive-glow z-1" />
      )}
      <div className="relative z-3 h-full w-full">{children}</div>
    </div>
  )
}
