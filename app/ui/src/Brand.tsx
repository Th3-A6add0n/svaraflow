import logo from '../../../assets/branding/svaraflow-logo.svg';
import wordmark from '../../../assets/branding/svaraflow-wordmark.svg';

type LogoProps = {
  size: number;
  className?: string;
  alt?: string;
};

export function Logo({ size, className, alt = '' }: LogoProps) {
  return (
    <img
      className={className}
      src={logo}
      width={size}
      height={size}
      alt={alt}
    />
  );
}

export function Wordmark({ className }: { className?: string }) {
  return (
    <img
      className={className}
      src={wordmark}
      width={102}
      height={26}
      alt="SvaraFlow"
    />
  );
}
