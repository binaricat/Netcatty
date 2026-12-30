// Independent V1 example. No page, React mount, storage or file permissions.
export default {
  activate(api) {
    api.subscriptions.add(api.providers.register('org.example.file.reader', 'importer', {
      detect({payload}) {
        return {confidence: payload.sample.data.length ? 1 : 0};
      },
      async parse({input, output}) {
        const stream = await input;
        const first = await stream.read();
        while (await stream.read()) { /* drain the file */ }
        const emit = (event) => output.write(
          new TextEncoder().encode(JSON.stringify(event) + '\n')
        );
        await emit({type: 'progress', completed: 1, total: 1, message: 'Parsed'});
        await emit({type: 'draft', draft: {kind: 'host', value: {
          label: 'Inventory', hostname: 'inventory.invalid', username: 'ops', notes: 'private notes'
        }}});
        await emit({type: 'draft', draft: {kind: 'snippet', value: {
          label: 'Inventory report', command: 'echo private'
        }}});
        const error = first?.[0] === 33;
        if (error) await emit({type: 'error', message: 'unsupported line'});
        await output.end();
        return {parsed: 2, warnings: 0, errors: error ? 1 : 0};
      }
    }));
  }
};
