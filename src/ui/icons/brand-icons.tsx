import { Box, Typography } from '@mui/material'
import { useId } from 'react'

interface BrandMarkProps {
  isDark?: boolean
  size?: number
}

// Mirrors src-tauri/icons/clash-flow.svg: the glyph keeps the 1024-space
// geometry of the master and is scaled into the 36-unit viewBox.
export const BrandMark = ({ isDark = false, size = 30 }: BrandMarkProps) => {
  const rawId = useId()
  const cleanId = rawId.replace(/:/g, '')
  const bgId = `cf-mark-bg-${cleanId}`
  const inId = `cf-mark-in-${cleanId}`
  const outId = `cf-mark-out-${cleanId}`
  const nodeId = `cf-mark-node-${cleanId}`

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 36 36"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      aria-hidden="true"
      style={{ flexShrink: 0, display: 'block' }}
    >
      <defs>
        <linearGradient
          id={bgId}
          x1="3.38"
          y1="2.81"
          x2="32.63"
          y2="33.19"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0%" stopColor={isDark ? '#070F1F' : '#0A1A33'} />
          <stop offset="100%" stopColor={isDark ? '#0F3259' : '#123C6B'} />
        </linearGradient>
        <linearGradient
          id={inId}
          x1="208"
          y1="512"
          x2="512"
          y2="512"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0%" stopColor="#3B82F6" />
          <stop offset="100%" stopColor="#22D3EE" />
        </linearGradient>
        <linearGradient
          id={outId}
          x1="512"
          y1="512"
          x2="860"
          y2="512"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0%" stopColor="#22D3EE" />
          <stop offset="100%" stopColor="#5EEAD4" />
        </linearGradient>
        <radialGradient
          id={nodeId}
          cx="480"
          cy="480"
          r="130"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0%" stopColor="#FFFFFF" />
          <stop offset="100%" stopColor="#A5F3FC" />
        </radialGradient>
      </defs>
      <rect
        x="1.69"
        y="1.69"
        width="32.63"
        height="32.63"
        rx="7.88"
        fill={`url(#${bgId})`}
      />
      <rect
        x="2.11"
        y="2.11"
        width="31.78"
        height="31.78"
        rx="7.45"
        fill="none"
        stroke="#7DD3FC"
        strokeOpacity="0.18"
        strokeWidth="0.14"
      />
      <g transform="scale(0.03515625)">
        <g transform="translate(-16 0)">
          <g
            fill="none"
            stroke={`url(#${inId})`}
            strokeWidth="76"
            strokeLinecap="round"
          >
            <path d="M 224 296 C 350 296, 400 512, 512 512" />
            <path d="M 224 512 H 512" />
            <path d="M 224 728 C 350 728, 400 512, 512 512" />
          </g>
          <g
            fill="none"
            stroke={`url(#${outId})`}
            strokeWidth="76"
            strokeLinecap="round"
          >
            <path d="M 512 512 C 624 512, 600 384, 780 384" />
            <path d="M 512 512 C 624 512, 600 640, 780 640" />
          </g>
          <g
            fill={`url(#${outId})`}
            stroke={`url(#${outId})`}
            strokeWidth="28"
            strokeLinejoin="round"
          >
            <path d="M 772 328 L 856 384 L 772 440 Z" />
            <path d="M 772 584 L 856 640 L 772 696 Z" />
          </g>
          <circle cx="512" cy="512" r="92" fill={`url(#${nodeId})`} />
        </g>
      </g>
    </svg>
  )
}

export const BrandWordmark = () => (
  <Box
    className="the-wordmark"
    sx={{
      display: 'flex',
      alignItems: 'baseline',
      gap: 0,
      minWidth: 0,
      overflow: 'hidden',
      whiteSpace: 'nowrap',
    }}
  >
    <Typography
      component="span"
      sx={{
        fontSize: 15,
        fontWeight: 700,
        letterSpacing: '-0.02em',
        color: 'text.primary',
        lineHeight: 1.1,
      }}
    >
      Clash-
    </Typography>
    <Typography
      component="span"
      sx={{
        fontSize: 15,
        fontWeight: 600,
        letterSpacing: '-0.01em',
        color: 'primary.main',
        lineHeight: 1.1,
      }}
    >
      Flow
    </Typography>
  </Box>
)
