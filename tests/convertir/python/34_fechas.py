from datetime import datetime, date, timedelta

d = date(2024, 2, 28)
print(d, d + timedelta(days=2), d.year, d.month, d.day)
print(d.strftime("%d/%m/%Y"), d.weekday(), d.isoformat())
t = datetime(2024, 1, 15, 9, 30)
print(t, t.strftime("%H:%M"), t.hour, t + timedelta(hours=20))
fin = datetime.strptime("2024-03-01 10:00", "%Y-%m-%d %H:%M")
diferencia = fin - t
print(diferencia.days, diferencia.total_seconds(), diferencia)
print(date(2024, 1, 1) < d, (date(2024, 12, 25) - d).days)
