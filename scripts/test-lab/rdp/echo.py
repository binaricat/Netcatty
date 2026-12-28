"""Run instead of desktop.py in a fresh isolated lab for rdp_desktop_echo."""
import tkinter as tk

root = tk.Tk()
root.overrideredirect(True)
root.geometry('800x600+0+0')
root.configure(bg='#203060')
label = tk.Label(root, text='RDP input lab', font=('DejaVu Sans', 24))
label.place(relx=.5, rely=.5, anchor='center')
typed = ''
clicked = False


def click(event):
    global clicked
    clicked = (event.x_root, event.y_root) == (91, 113)
    root.focus_force()


def key(event):
    global clicked, typed
    if clicked and event.char:
        typed += event.char
        clicked = False
        label.configure(text=typed)
        root.configure(bg={'a': '#208040', 'ab': '#a04060'}.get(typed, '#c02020'))


root.bind('<Button-1>', click)
root.bind('<KeyPress>', key)
root.mainloop()
