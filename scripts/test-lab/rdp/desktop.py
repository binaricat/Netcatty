import tkinter as tk

root = tk.Tk()
root.overrideredirect(True)
root.geometry(f'{root.winfo_screenwidth()}x{root.winfo_screenheight()}+0+0')
root.configure(bg='#10243b')
panel = tk.Frame(root, bg='#10243b')
panel.place(relx=.5, rely=.5, anchor='center')
for text, color in [('NETCATTY   /   RDP LAB', '#65e7be'), ('Click anywhere and type', 'white')]:
    tk.Label(panel, text=text, font=('DejaVu Sans', 24), fg=color, bg='#10243b').pack(pady=12)
position = tk.Label(panel, text='Pointer: waiting', font=('DejaVu Sans Mono', 18), bg='#10243b', fg='#ffc36b')
position.pack(pady=12)
entry = tk.Entry(panel, font=('DejaVu Sans Mono', 22), width=24, insertofftime=0)
entry.pack(ipady=10)


def click(event):
    position.configure(text=f'Pointer: {event.x_root}, {event.y_root}')
    entry.focus_force()


root.bind('<Button-1>', click)
root.mainloop()
