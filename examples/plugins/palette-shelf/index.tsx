import React, { useState } from "react";
import { definePlugin } from "@netcatty/plugin-sdk";
import { Box, Button, Stack, Text, VirtualList, registerHostReactView } from "@netcatty/plugin-sdk/semantic";

const colors = ["primary", "success", "warning", "danger", "muted"] as const;

function Palette({ index }: { index: number }) {
  return <Stack direction="row" gap={4}>
    {Array.from({ length: 6 }, (_, i) =>
      <Box key={i} radius="sm" surface={colors[Math.floor(index / (5 ** i)) % 5]}
        layout={{ width: 24, height: 24 }} />)}
  </Stack>;
}

function Shelf() {
  const [selected, select] = useState(0);
  return <Stack gap={12} layout={{ p: 16 }}>
    <Text weight="semibold">Palette Shelf</Text>
    <Stack direction="row" align="center" gap={16}>
      <Palette index={selected} />
      <Text>{'Selected ' + (selected + 1)}</Text>
    </Stack>
    <VirtualList count={10000} height={320} rowHeight={40} renderRow={index =>
      <Stack direction="row" align="center" gap={16} layout={{ height: 40 }}>
        <Palette index={index} />
        <Button variant={index === selected ? "primary" : "outline"} onClick={() => select(index)}>
          {'Pick ' + (index + 1)}
        </Button>
      </Stack>
    } />
  </Stack>;
}

export default definePlugin({
  activate(context) {
    context.subscriptions.add(registerHostReactView(context.views, "com.netcatty.palette-shelf.vault", Shelf));
  }
});
