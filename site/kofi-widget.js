const accent = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#9718ed";
const rgb = accent.match(/^#([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i);
const luminance = rgb && rgb.slice(1).map((hex) => {
  const channel = Number.parseInt(hex, 16) / 255;
  return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
}).reduce((sum, channel, index) => sum + channel * [0.2126, 0.7152, 0.0722][index], 0);

window.kofiWidgetOverlay?.draw("zyndrax", {
  type: "floating-chat",
  "floating-chat.donateButton.text": "Support Veloly",
  "floating-chat.donateButton.background-color": accent,
  "floating-chat.donateButton.text-color": luminance !== undefined && luminance > 0.179 ? "#111018" : "#ffffff",
});
