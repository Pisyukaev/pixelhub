export interface ConfigSearchPreset {
  value: string;
  label: string;
}

export type SearchFieldKind =
  | 'worldTime'
  | 'crypto'
  | 'usStock'
  | 'currency'
  | 'youtube'
  | 'generic';

export function detectSearchFieldKind(itemId: string): SearchFieldKind {
  const id = itemId.toLowerCase();
  if (id.includes('worldtime')) return 'worldTime';
  if (id.includes('currencysearch')) return 'crypto';
  if (id.includes('exchangerate')) return 'currency';
  if (id.includes('iexstock') || id.includes('usstock')) return 'usStock';
  if (id.includes('youtube')) return 'youtube';
  return 'generic';
}

export const WORLD_TIME_PRESETS: ConfigSearchPreset[] = [
  { value: 'MSK-3#Moscow#', label: 'Europe/Moscow (UTC+3)' },
  { value: 'MSK-3#Saint Petersburg#', label: 'Europe/Saint Petersburg (UTC+3)' },
  { value: 'GMT0BST,M3.5.0/1,M10.5.0#London#', label: 'Europe/London' },
  { value: 'WET0WEST,M3.5.0/1,M10.5.0#Lisbon#', label: 'Europe/Lisbon' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Berlin#', label: 'Europe/Berlin' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Paris#', label: 'Europe/Paris' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Amsterdam#', label: 'Europe/Amsterdam' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Madrid#', label: 'Europe/Madrid' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Rome#', label: 'Europe/Rome' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Zurich#', label: 'Europe/Zurich' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Prague#', label: 'Europe/Prague' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Warsaw#', label: 'Europe/Warsaw' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Belgrade#', label: 'Europe/Belgrade' },
  { value: 'CET-1CEST,M3.5.0,M10.5.0/3#Stockholm#', label: 'Europe/Stockholm' },
  { value: 'EET-2EEST,M3.5.0/3,M10.5.0/4#Helsinki#', label: 'Europe/Helsinki' },
  { value: 'EET-2EEST,M3.5.0/3,M10.5.0/4#Kyiv#', label: 'Europe/Kyiv' },
  { value: 'EET-2EEST,M3.5.0/3,M10.5.0/4#Athens#', label: 'Europe/Athens' },
  { value: 'TRT-3#Istanbul#', label: 'Europe/Istanbul (UTC+3)' },
  { value: 'MSK-3#Minsk#', label: 'Europe/Minsk (UTC+3)' },
  { value: 'GET-4#Tbilisi#', label: 'Asia/Tbilisi (UTC+4)' },
  { value: 'AMT-4#Yerevan#', label: 'Asia/Yerevan (UTC+4)' },
  { value: 'GST-4#Dubai#', label: 'Asia/Dubai (UTC+4)' },
  { value: 'ALMT-5#Almaty#', label: 'Asia/Almaty (UTC+5)' },
  { value: 'UZT-5#Tashkent#', label: 'Asia/Tashkent (UTC+5)' },
  { value: 'IST-5:30#Mumbai#', label: 'Asia/Mumbai (UTC+5:30)' },
  { value: 'ICT-7#Bangkok#', label: 'Asia/Bangkok (UTC+7)' },
  { value: 'SGT-8#Singapore#', label: 'Asia/Singapore (UTC+8)' },
  { value: 'CST-8#Shanghai#', label: 'Asia/Shanghai (UTC+8)' },
  { value: 'HKT-8#Hong Kong#', label: 'Asia/Hong Kong (UTC+8)' },
  { value: 'CST-8#Taipei#', label: 'Asia/Taipei (UTC+8)' },
  { value: 'JST-9#Tokyo#', label: 'Asia/Tokyo (UTC+9)' },
  { value: 'KST-9#Seoul#', label: 'Asia/Seoul (UTC+9)' },
  { value: 'AEST-10AEDT,M10.1.0,M4.1.0/3#Sydney#', label: 'Australia/Sydney' },
  { value: 'NZST-12NZDT,M9.5.0,M4.1.0/3#Auckland#', label: 'Pacific/Auckland' },
  { value: 'EST5EDT,M3.2.0,M11.1.0#New York#', label: 'America/New York' },
  { value: 'EST5EDT,M3.2.0,M11.1.0#Toronto#', label: 'America/Toronto' },
  { value: 'CST6CDT,M3.2.0,M11.1.0#Chicago#', label: 'America/Chicago' },
  { value: 'MST7MDT,M3.2.0,M11.1.0#Denver#', label: 'America/Denver' },
  { value: 'PST8PDT,M3.2.0,M11.1.0#Los Angeles#', label: 'America/Los Angeles' },
  { value: 'BRT3#Sao Paulo#', label: 'America/Sao Paulo (UTC-3)' },
];

export const CRYPTO_PRESETS: ConfigSearchPreset[] = [
  { value: 'BTC', label: 'Bitcoin (BTC)' },
  { value: 'ETH', label: 'Ethereum (ETH)' },
  { value: 'SOL', label: 'Solana (SOL)' },
  { value: 'TON', label: 'Toncoin (TON)' },
  { value: 'BNB', label: 'BNB (BNB)' },
  { value: 'XRP', label: 'XRP (XRP)' },
  { value: 'DOGE', label: 'Dogecoin (DOGE)' },
  { value: 'USDT', label: 'Tether (USDT)' },
  { value: 'LTC', label: 'Litecoin (LTC)' },
  { value: 'ADA', label: 'Cardano (ADA)' },
  { value: 'ETC', label: 'Ethereum Classic (ETC)' },
];

export const US_STOCK_PRESETS: ConfigSearchPreset[] = [
  { value: 'AAPL', label: 'Apple (AAPL)' },
  { value: 'MSFT', label: 'Microsoft (MSFT)' },
  { value: 'NVDA', label: 'NVIDIA (NVDA)' },
  { value: 'GOOGL', label: 'Alphabet (GOOGL)' },
  { value: 'AMZN', label: 'Amazon (AMZN)' },
  { value: 'TSLA', label: 'Tesla (TSLA)' },
  { value: 'META', label: 'Meta (META)' },
  { value: 'SPY', label: 'S&P 500 ETF (SPY)' },
  { value: 'QQQ', label: 'Nasdaq 100 ETF (QQQ)' },
  { value: 'DJI', label: 'Dow Jones (DJI)' },
  { value: 'INX', label: 'S&P 500 (INX)' },
];

export const CURRENCY_PRESETS: ConfigSearchPreset[] = [
  { value: 'USD', label: 'US Dollar (USD)' },
  { value: 'EUR', label: 'Euro (EUR)' },
  { value: 'RUB', label: 'Russian Ruble (RUB)' },
  { value: 'CNY', label: 'Chinese Yuan (CNY)' },
  { value: 'GBP', label: 'British Pound (GBP)' },
  { value: 'JPY', label: 'Japanese Yen (JPY)' },
  { value: 'KRW', label: 'South Korean Won (KRW)' },
  { value: 'CHF', label: 'Swiss Franc (CHF)' },
  { value: 'AED', label: 'UAE Dirham (AED)' },
  { value: 'TRY', label: 'Turkish Lira (TRY)' },
  { value: 'KZT', label: 'Kazakhstani Tenge (KZT)' },
];

export function presetsForKind(kind: SearchFieldKind): ConfigSearchPreset[] {
  switch (kind) {
    case 'worldTime':
      return WORLD_TIME_PRESETS;
    case 'crypto':
      return CRYPTO_PRESETS;
    case 'usStock':
      return US_STOCK_PRESETS;
    case 'currency':
      return CURRENCY_PRESETS;
    default:
      return [];
  }
}
