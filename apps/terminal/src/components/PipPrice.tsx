import { memo } from "react";

interface PipPriceProps {
  value: string | undefined;
  digits?: number;
}

/**
 * Formats FX prices with TradingView-style superscript pipette (last fractional digit)
 * for 5-digit (EURUSD) or 3-digit (USDJPY) quotes without altering numeric string precision.
 */
export const PipPrice = memo(function PipPrice({
  value,
  digits = 5,
}: PipPriceProps) {
  if (!value) return <>—</>;
  const dotIdx = value.indexOf(".");
  if (dotIdx === -1) return <>{value}</>;

  const fracLen = value.length - dotIdx - 1;
  if ((digits === 5 || digits === 3) && fracLen >= digits && value.length >= 2) {
    const head = value.slice(0, -1);
    const pipette = value.slice(-1);
    return (
      <>
        {head}
        <sup className="pipette">{pipette}</sup>
      </>
    );
  }
  return <>{value}</>;
});
